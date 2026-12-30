#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
#[cfg(windows)]
mod appearance;
#[cfg(windows)]
mod navigation;
mod sharing;
mod property_columns;
mod property_summary;
#[cfg(windows)]
mod folder_stats;
mod shell_ext;
mod engine_worker;
mod index_daemon;
mod index_storage;
#[cfg(windows)]
mod search_expr;
#[cfg(windows)]
mod fulltext;
mod menu_model;
#[cfg(windows)]
mod image_queue;
mod renderer;
#[cfg(any(windows, test))]
mod ink;
mod state;
mod cloud;
mod tags;
#[cfg(windows)]
mod transfer_sources;
mod transfer_report;
mod daily;
mod handoff;
#[cfg(windows)]
mod registered_preview;
#[cfg(windows)]
mod playback;

#[cfg(not(windows))]
fn main() {
    println!("luma-files targets Windows 11.");
}

#[cfg(windows)]
fn main() {
    if let Some(code) = engine_worker::win::drive_helper_exit() {
        std::process::exit(code);
    }
    if let Some(code) = registered_preview::helper_exit() {
        std::process::exit(code);
    }
    if let Some(code) = shell_ext::try_run_shell_helper_cli() {
        std::process::exit(code);
    }
    win_app::run();
}

/// 普通预览快捷键只处理首次按下，重复键只消费消息。
#[cfg(any(windows, test))]
fn preview_shortcut(vk: usize, alt: bool, other_modifier: bool, repeat: bool,
    input: state::InputFocus, composing: bool, popup: bool) -> Option<bool> {
    (vk == 0x50 && alt && !other_modifier && input == state::InputFocus::None
        && !composing && !popup).then_some(!repeat)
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



/// Decides whether pressing LMB on a file row (filename zone OR blank columns) should preserve
/// the existing selection and arm drag immediately, deferring single-item collapse until LMB up.
/// Returns `(preserve_and_arm_drag, defer_collapse_on_up)`.
pub(crate) fn drag_effect(
    ctrl_down: bool,
    shift_down: bool,
    alt_down: bool,
    same_drive_target: bool,
) -> crate::state::DragEffect {
    if alt_down || (ctrl_down && shift_down) {
        crate::state::DragEffect::Link
    } else if shift_down {
        crate::state::DragEffect::Move
    } else if ctrl_down {
        crate::state::DragEffect::Copy
    } else if same_drive_target {
        crate::state::DragEffect::Move
    } else {
        crate::state::DragEffect::Copy
    }
}

pub(crate) fn format_drag_capsule_feedback_effect(
    count: usize,
    effect: crate::state::DragEffect,
    target_label: Option<&str>,
) -> (bool, String) {
    let is_copy = effect != crate::state::DragEffect::Move;
    let verb = effect.verb();
    let label = match target_label {
        Some(t) if !t.is_empty() => format!("{verb} {count} 项 → {t}"),
        _ => format!("{verb} {count} 项"),
    };
    (is_copy, label)
}

/// Computes `(is_copy, capsule_label)` for drag feedback strictly from Ctrl key +
/// same-drive check (never overridden by default Win32 `DROPEFFECT_COPY`).
#[cfg(test)]
pub(crate) fn format_drag_capsule_feedback(
    count: usize,
    ctrl_down: bool,
    same_drive_target: bool,
    target_label: Option<&str>,
) -> (bool, String) {
    let effect = drag_effect(ctrl_down, false, false, same_drive_target);
    format_drag_capsule_feedback_effect(count, effect, target_label)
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

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const LUMA_FILES_MERGE_TAB_MAGIC: usize = 0x4C46_4D54; // "LFMT"

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MergeTabPayload {
    #[serde(default)]
    receipt: Option<u128>,
    #[serde(default)]
    pub panes:Option<[crate::handoff::Snapshot;2]>,
    pub left_path: String,
    pub right_path: String,
    pub dual_pane: bool,
    pub active_pane: crate::state::PaneId,
    pub view_mode: crate::state::ViewStyle,
    pub sort_col: crate::state::SortField,
    pub sort_asc: bool,
    #[serde(default)]
    pub insert_ratio_x: Option<f32>,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_merge_tab_insert_index(tab_count: usize, insert_ratio_x: Option<f32>) -> usize {
    match insert_ratio_x {
        Some(ratio) if ratio.is_finite() => {
            let clamped = ratio.clamp(0.0, 1.0);
            ((clamped * (tab_count as f32)).round() as usize).min(tab_count)
        }
        _ => tab_count,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_tab_bar_insert_ratio(cursor_x: i32, rect_left: i32, rect_right: i32) -> f32 {
    let width = (rect_right - rect_left).max(1) as f32;
    ((cursor_x - rect_left) as f32 / width).clamp(0.0, 1.0)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn point_in_tab_bar_strip(
    sx: i32,
    sy: i32,
    rect_left: i32,
    rect_top: i32,
    rect_right: i32,
    rect_bottom: i32,
    dpi: u32,
) -> bool {
    let win_h = (rect_bottom - rect_top).max(0);
    if rect_right <= rect_left || win_h <= 0 {
        return false;
    }
    let scale = (dpi.max(96) as f32) / 96.0;
    let strip_h = ((64.0 * scale).round() as i32).min(win_h);
    sx >= rect_left && sx < rect_right && sy >= rect_top && sy < rect_top + strip_h
}

#[cfg(windows)]
mod win_app {
    use crate::config::load_config;
    use crate::engine_worker::win::{
        AddressOutcome, EngineController, WorkerCmd, WorkerEvent, WM_LUMA_FILES_UPDATE,
    };
    use crate::renderer::win::{FilesRenderer, HitTarget};
    use crate::state::{
        format_bytes_adaptive, normalize_path_key, ActivePopup, BatchProgressUi, BlankSubmenu, FileCtxSubmenu, DragEffect, DragVisualState, DeletePrepare, DeleteReport,
        step_inertial_scroll, DetailsColKind, DetailsColumnWidths, InputFocus, LumaFilesState, MotionLevel, PaneId, PreviewContentUi, detect_folder_template, FolderTemplate, PropertiesModalState, PropsTab, ViewStyle,
    };
    use crate::tags;
    use crate::state::MenuChild;
    use luma_ui::file_menu::FileSlot;
    use crate::transfer_sources::TransferSources;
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
        ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        HDC, HBITMAP, HGDIOBJ, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ScreenToClient,
        SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        LogicalToPhysicalPointForPerMonitorDPI, SetThreadDpiAwarenessContext};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData, COPYDATASTRUCT,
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
        IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize,
        RegisterDragDrop, RevokeDragDrop, DROPEFFECT_MOVE,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
        VK_APPS, VK_ESCAPE, VK_F10, VK_F2, VK_F5, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
        VK_SHIFT, VK_SPACE, VK_UP,
    };
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint,
        SetCurrentProcessExplicitAppUserModelID, HDROP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetAncestor, GetClassNameW, GetClientRect, GA_ROOT, HWND_BROADCAST, RegisterWindowMessageW,
        GetMessageW, GetSystemMetrics, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, KillTimer, LoadCursorW,
        DestroyWindow, GetCursorPos, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        SetTimer, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow, CS_DBLCLKS,
        CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SW_HIDE, ULW_ALPHA, WM_ACTIVATEAPP, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDC_SIZEWE, MSG, NCCALCSIZE_PARAMS, SetCursor,
        SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_DROPFILES,
        WM_DEVICECHANGE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WindowFromPoint, WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN, WNDCLASSW,
        WS_OVERLAPPEDWINDOW,
    };

    const TIMER_SPACE_HOLD: usize = 101;
    const TIMER_TOAST_CLEAR: usize = 102;
    const TIMER_PROGRESS_CLEAR: usize = 103;
    const TIMER_OLE_DRAG_CAPSULE: usize = 104;
    const TIMER_SMOOTH_SCROLL: usize = 105;
    const TIMER_DRAG_CAPSULE_PENDULUM: usize = 201;
    const TIMER_DEFERRED_ICONS: usize = 106;
    const TIMER_SEARCH_DEBOUNCE: usize = 107;
    const TIMER_LOADING_WATCHDOG: usize = 108;
    const TIMER_HOVER_PREWARM: usize = 109;
    const WM_MOUSELEAVE: u32 = 0x02A3;

    fn track_pointer_leave(hwnd: HWND) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE};
        let mut request = TRACKMOUSEEVENT {
            cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe { TrackMouseEvent(&mut request).is_ok() }
    }
    const TIMER_TAGS: usize = 111;
    const TIMER_MENU_AIM: usize = 0x6D41;
    const TIMER_SELECT:usize=114;
    const TIMER_TRANSFER_PROGRESS: usize = 0x6D42;
    const TIMER_VOLUMES: usize = 112;
    const WM_PRINT_FAILURE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 36;
    const WM_MENU_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 34;

    fn arm_loading_watchdog(hwnd: HWND) {
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_LOADING_WATCHDOG, 1000, None);
        }
    }

    fn wm_folder_options()->u32 {
        static ID:std::sync::OnceLock<u32>=std::sync::OnceLock::new();
        *ID.get_or_init(|| unsafe{RegisterWindowMessageW(w!("LumaShell.ShowFolderOptions"))})
    }

    fn wm_reload_theme_id() -> u32 {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LumaShell.ReloadShellConfig")) })
    }

    fn wm_reload_files_config_id() -> u32 {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LumaShell.ReloadFilesConfig")) })
    }
    const CF_UNICODETEXT_ID: u32 = 13;
    const CF_HDROP_ID: u32 = 15;
    const DBT_DEVNODES_CHANGED_ID: usize = 0x0007;
    const DBT_DEVICEARRIVAL_ID: usize = 0x8000;
    const DBT_DEVICEREMOVECOMPLETE_ID: usize = 0x8004;
    const WM_IME_STARTCOMPOSITION_ID: u32 = 0x010D;
    const WM_IME_COMPOSITION_ID: u32 = 0x010F;
    const WM_MBUTTONDOWN_ID: u32 = 0x0207;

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
        pendulum: luma_ui::drag_capsule::Pendant,
        canvas: Option<LayerCanvas>,
        tab_hint: bool,
        exit: Option<(Instant, POINT, bool)>,
        last_cursor_x: Option<i32>,
        last_tick: Instant,
    }

    thread_local! {
        static DRAG_CAPSULE: RefCell<Option<DragCapsuleCtx>> = const { RefCell::new(None) };
    }

    struct MenuDpi(DPI_AWARENESS_CONTEXT);

    impl MenuDpi {
        fn enter() -> Self {
            Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
        }
    }

    impl Drop for MenuDpi {
        fn drop(&mut self) {
            if !self.0.0.is_null() {
                unsafe { let _ = SetThreadDpiAwarenessContext(self.0); }
            }
        }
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

    struct LayerCanvas {
        key: (i32, i32, u32),
        mem_dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        target: Option<ID2D1DCRenderTarget>,
    }

    impl Drop for LayerCanvas {
        fn drop(&mut self) {
            self.target.take();
            unsafe {
                let _ = SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.bitmap.into());
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }

    fn acquire_canvas(
        cache: &mut Option<LayerCanvas>, d2d_factory: &ID2D1Factory,
        key: (i32, i32, u32),
    ) -> Option<bool> {
        if cache.as_ref().is_some_and(|c| c.key == key) { return Some(false); }
        *cache = None;
        let (w_px, h_px, dpi) = key;
        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() { return None; }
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
                    return None;
                }
            };
            let old_obj = SelectObject(mem_dc, hbm.into());
            let mut surface = LayerCanvas { key, mem_dc, bitmap: hbm, old: old_obj, target: None };
            if old_obj.is_invalid() { return None; }
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            };
            let target = d2d_factory.CreateDCRenderTarget(&props).ok()?;
            target.BindDC(mem_dc, &RECT { left: 0, top: 0, right: w_px, bottom: h_px }).ok()?;
            surface.target = Some(target);
            *cache = Some(surface);
            tracing::trace!(target: "luma_files::menu", w_px, h_px, dpi, "surface_create");
            Some(true)
        }
    }

    fn visual_frame_delta(dt: f32) -> f32 { dt.min(0.025) }

    #[test]
    fn menu_frame_reuses_canvas_until_resize_or_dpi_change() {
        use windows::Win32::Graphics::Direct2D::{D2D1CreateFactory, D2D1_FACTORY_TYPE_SINGLE_THREADED};
        let factory: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap() };
        let mut cache = None;
        for key in [(200, 330, 96), (320, 330, 96), (320, 330, 144)] {
            assert_eq!(acquire_canvas(&mut cache, &factory, key), Some(true));
            for _ in 0..30 {
                assert_eq!(acquire_canvas(&mut cache, &factory, key), Some(false));
                let target = cache.as_ref().unwrap().target.as_ref().unwrap();
                unsafe {
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F::default()));
                    target.EndDraw(None, None).unwrap();
                }
            }
        }
    }

    #[test]
    fn menu_frame_stall_keeps_intermediate_frames_and_reverses() {
        let mut anim = shell_core::anim::PopupOriginAnim::closed();
        anim.open_from(42., 24.);
        if shell_core::anim::effective_motion_level() == 0 {
            assert_eq!(anim.progress.value, 1.);
            return;
        }
        for _ in 0..6 { anim.step(0.016); }
        let before = anim.progress.value;
        assert!(anim.step(visual_frame_delta(0.18)));
        assert!(anim.progress.value > before && anim.progress.value < 0.95);
        anim.close_to_origin();
        for _ in 0..6 { anim.step(0.016); }
        assert!(anim.step(visual_frame_delta(0.18)));
        let mid = anim.progress.value;
        anim.open_from(42., 24.);
        assert_eq!(anim.progress.value, mid);
        for _ in 0..20 { anim.step(0.016); }
        assert_eq!(anim.progress.value, 1.);
        assert!(!anim.active);
    }

    fn present_layered_d2d_overlay<F, R>(
        cache: &mut Option<LayerCanvas>,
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
            let fresh = acquire_canvas(cache, d2d_factory, (w_px, h_px, dpi))?;
            let canvas = cache.as_ref()?;
            let mem_dc = canvas.mem_dc;
            let dc_rt = canvas.target.as_ref()?;
            dc_rt.BeginDraw();
            dc_rt.Clear(Some(&D2D1_COLOR_F::default()));
            let out = draw_fn(dc_rt);
            if dc_rt.EndDraw(None, None).is_err() {
                *cache = None;
                return None;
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
            if UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&sz),
                Some(mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            ).is_err() {
                *cache = None;
                return None;
            }
            if fresh && SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                screen_x,
                screen_y,
                w_px,
                h_px,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ).is_err() {
                *cache = None;
                return None;
            }
            Some(out)
        }
    }

    fn present_drag_capsule(dc: &mut DragCapsuleCtx, pt: POINT, work: RECT, dpi: u32) {
        let angle = if shell_core::anim::effective_motion_level() == 0 {
            0.
        } else {
            luma_ui::drag_capsule::swing(dc.pendulum.angle_rad)
        };
        let ((x, y), (w, h), capsule) = luma_ui::drag_capsule::Capsule::overlay(
            (pt.x, pt.y), (work.left, work.top, work.right, work.bottom), dpi, &dc.label, angle,
        );
        let (exit, retract) = dc.exit.map_or((0.,false),|(start,_,retract)|{
            let t=(start.elapsed().as_secs_f32()/0.125).min(1.);
            (1.-(1.-t).powi(3),retract)
        });
        let _ = present_layered_d2d_overlay(&mut dc.canvas, dc.hwnd, &dc.d2d_factory, x, y, w, h, dpi, |rt| {
            capsule.draw_phase(rt, &dc.font_center, &dc.label, dc.is_copy,exit,retract);
        });
    }

    fn show_global_drag_capsule(label: &str, is_copy: bool) {
        show_drag_hint(label,is_copy,false);
    }

    fn show_drag_hint(label: &str, is_copy: bool, tab:bool) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let (work, dpi) = monitor_work_and_dpi_at(pt);
        let dpi_scale = (dpi.max(96) as f32) / 96.0;
        DRAG_CAPSULE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(dc) = guard.as_mut() {
                if !dc.visible {
                    tracing::debug!(target: "luma_files::drag", dpi, ole = dc.ole_drag_active, "显示拖动提示");
                }
                dc.tab_hint=tab;
                dc.exit=None;
                dc.label.clear();
                dc.label.push_str(label);
                dc.is_copy = is_copy;
                dc.visible = true;
                let now_p = Instant::now();
                let dt_p = now_p.duration_since(dc.last_tick).as_secs_f32().clamp(0.004, 0.05);
                dc.last_tick = now_p;
                if let Some(prev_x) = dc.last_cursor_x.replace(pt.x) {
                    let vx_dip = ((pt.x - prev_x) as f32 / dpi_scale) / dt_p;
                    dc.pendulum.apply_velocity(vx_dip);
                }
                let still_swinging = dc.pendulum.step(dt_p);
                present_drag_capsule(dc, pt, work, dpi);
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
            let effect = crate::drag_effect(
                is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
            );
            Some(crate::format_drag_capsule_feedback_effect(
                srcs.len(),
                effect,
                dest_lbl.as_deref(),
            ))
        } else {
            None
        };

        let (work, dpi) = monitor_work_and_dpi_at(pt);
        let dpi_scale = (dpi.max(96) as f32) / 96.0;
        DRAG_CAPSULE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(dc) = guard.as_mut() {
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
                    let vx_dip = ((pt.x - prev_x) as f32 / dpi_scale) / dt_p;
                    dc.pendulum.apply_velocity(vx_dip);
                }
                let _ = dc.pendulum.step(dt_p);
                present_drag_capsule(dc, pt, work, dpi);
            }
        });
    }

    fn set_ole_drag_capsule_guard(active: bool, src_pane: PaneId, sources: Vec<PathBuf>) {
        DRAG_CAPSULE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(dc) = guard.as_mut() {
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
            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(dc) = guard.as_mut() {
                if !force && dc.ole_drag_active {
                    return;
                }
                if dc.visible {
                    if !force && dc.tab_hint && shell_core::anim::effective_motion_level()>0 {
                        if dc.exit.is_some(){return;}
                        let mut pt=POINT::default();
                        if unsafe {GetCursorPos(&mut pt)}.is_ok()
                            && unsafe {SetTimer(Some(dc.hwnd), TIMER_DRAG_CAPSULE_PENDULUM, 8, None)} != 0 {
                            dc.exit=Some((Instant::now(),pt,unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } < 0));
                            return;
                        }
                    }
                    dc.visible = false;
                    dc.canvas=None;
                    dc.exit=None;
                    dc.pendulum = Default::default();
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

    // 保留当前可见列的实际宽度，避免拖动相邻列时自动挤压。
    fn freeze_header_widths(ctx: &mut AppContext, pane: PaneId) {
        if ctx.state.col_widths.manual {return}
        if let Some((_,cols)) = ctx.renderer.headers.iter().find(|(p,_)| *p==pane) {
            for c in cols {
                use DetailsColKind as C;
                let kind=match c.id.as_str(){
                    "System.ItemNameDisplay"=>C::Name,
                    "System.DateModified"=>C::Modified,
                    "System.DateCreated"=>C::Created,
                    "System.ItemTypeText"=>C::FileType,
                    "System.FileExtension"=>C::Extension,
                    "System.Size"=>C::Size,
                    "Luma.Tag"=>C::Tag,
                    _=>continue,
                };
                ctx.state.col_widths.set_clamped(kind,c.rect.w);
            }
            ctx.state.col_widths.manual=true;
        }
    }

    fn cancel_all_pointer_drags(ctx: &mut AppContext) -> bool {
        let right_drag = ctx.right_press.take().filter(|_| ctx.state.drag_visual.is_some());
        if let Some(press) = right_drag {
            let count = ctx.state.drag_visual.as_ref().map(|d| d.sources.len()).unwrap_or(press.sources.len());
            let elapsed_ms = ctx.right_drag_started.take().map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
            tracing::info!(
                "drag_drop request={} category=right_drag effect=cancelled count={count} allowed=copy,move,link elapsed_ms={elapsed_ms}",
                ctx.state.ctx_menu_session_id
            );
        } else {
            ctx.right_drag_started = None;
        }
        let canceled = ctx.state.header.cancel();
        if canceled {ctx.pressed_button=None;}
        let resized = if let Some(widths) = ctx.before_resize.take() {
            ctx.state.col_widths=widths;
            true
        } else {false};
        if let Some((ref key,_,width)) = ctx.extra_col_resize_drag {
            ctx.state.extra_col_widths.insert(key.clone(),width);
        }
        ctx.input_text_drag = false;
        ctx.preview_text_drag = false;
        let had_picker_drag = ctx.state.open_with.as_mut().is_some_and(|m| {
            let dragging = m.chooser.dragging();
            m.chooser.release();
            dragging
        });
        let had_sb_drag = ctx.scrollbar_drag.take().is_some()
            || ctx.sidebar_scrollbar_drag.take().is_some();
        ctx.state.scrollbar_dragging_pane = None;
        ctx.state.sidebar_scrollbar_dragging = false;
        ctx.col_resize_drag = None;
        ctx.extra_col_resize_drag = None;
        ctx.tab_drag = None;
        ctx.state.pressed_pos = None;
        ctx.state.tile_motion.set_pressed(None);
        land_tab(ctx);
        ctx.drag_start = None;
        ctx.pending_collapse_click = None;
        ctx.marquee_start = None;
        hide_global_drag_capsule();
        let had_drag = ctx.state.drag_visual.take().is_some();
        let had_marquee = ctx.state.marquee_box.take().is_some();
        canceled || resized || had_drag || had_marquee || had_sb_drag || had_picker_drag
    }

    struct MarqueeDrag {
        pane: PaneId,
        x: f32,
        y: f32,
        tab: u64,
        generation: u64,
        additive: bool,
        original_primary: Option<String>,
        added: Vec<String>,
    }

    impl MarqueeDrag {
        // 绑定起框栏位和请求代次，保留追加选择的原始焦点。
        fn start(state: &LumaFilesState, pane: PaneId, x: f32, y: f32, additive: bool) -> Self {
            let tab = state.current_tab();
            let side = tab.pane(pane);
            Self {
                pane, x, y, additive, tab: tab.id, generation: side.active_request_id,
                original_primary: if additive { side.primary_selected.clone() } else { None },
                added: Vec::new(),
            }
        }

        // 只撤销上帧框选新增的项，再合入当前选框覆盖的行。
        fn update(&mut self, state: &mut LumaFilesState, indices: Vec<usize>) -> bool {
            if state.current_tab().id != self.tab
                || state.current_tab().pane(self.pane).active_request_id != self.generation {
                return false;
            }
            state.activate_pane(self.pane);
            let p = state.current_tab_mut().pane_mut(self.pane);
            if self.additive {
                for key in self.added.drain(..) {
                    p.selected_paths.remove(&key);
                }
                p.primary_selected.clone_from(&self.original_primary);
            } else {
                p.clear_selection();
                p.selection_anchor = None;
            }
            for idx in indices {
                if let Some(row) = p.entries.get(idx) {
                    let key = row.full_path.to_string_lossy().into_owned();
                    if p.primary_selected.is_none() {
                        p.primary_selected = Some(key.clone());
                    }
                    if self.additive {
                        if p.selected_paths.insert(key.clone()) {
                            self.added.push(key);
                        }
                    } else {
                        p.selected_paths.insert(key);
                    }
                }
            }
            true
        }
    }

    #[derive(Debug, Clone, Copy)]
    struct TabDragState {
        tab_id: u64,
        pointer_x: f32,
        anchor: f32,
        tab_idx: usize,
        start_x: f32,
        start_y: f32,
        detached: bool,
        window_moving: bool,
        start_screen: POINT,
        grab_offset: (i32, i32),
    }

    enum PendingTabRelease {
        SingleWindowMerge {
            payload: crate::MergeTabPayload,
            cursor: POINT,
        },
        MultiTabDetachOrMerge {
            tab_id: u64,
            payload: crate::MergeTabPayload,
            cursor: POINT,
        },
    }

    fn start_tab_drag(ctx: &AppContext, tab_idx: usize, x: f32, y: f32) -> TabDragState {
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let mut wr = RECT::default();
        let _ = unsafe { GetWindowRect(ctx.hwnd, &mut wr) };
        TabDragState {
            tab_id: ctx.state.tabs.get(tab_idx).map_or(u64::MAX,|t|t.id),
            pointer_x: x,
            anchor: ctx.renderer.tab_rects.get(tab_idx).map_or(0., |r|x-r.0),
            tab_idx,
            start_x: x,
            start_y: y,
            detached: false,
            window_moving: false,
            start_screen: pt,
            grab_offset: (pt.x - wr.left, pt.y - wr.top),
        }
    }

    fn advance_tab_drag(ctx:&mut AppContext, drag:&mut TabDragState, dt:f32) -> bool {
        let (left, _, right, _) = ctx.renderer.tab_strip_rect;
        let width = (right-left).max(120.);
        let state = &mut ctx.state;
        let count = state.tabs.len();
        let Some(from) = state.tabs.iter().position(|t|t.id == drag.tab_id) else {return false};
        let layout = luma_ui::tab_bar::compute_tab_strip_layout(width, count, state.tab_scroll_x);
        state.tab_scroll_x = layout.scroll_edge(drag.pointer_x-left, width, dt);
        let frame = luma_ui::tab_bar::compute_tab_strip_layout(width, count, state.tab_scroll_x);
        let (to, offset) = frame.drag_slot(drag.pointer_x-left-drag.anchor, width, count);
        let animate = motion_timer_ms(state.motion_level).is_some();
        if from != to {
            if animate {
                let sign = if to > from { 1. } else { -1. };
                for tab in &state.tabs[from.min(to)..=from.max(to)] {
                    if tab.id != drag.tab_id {state.tab_slides.shift(tab.id, sign*frame.pitch());}
                }
            }
            state.move_tab(from,to);
            tracing::debug!(target:"luma_files::drag",from,to,"标签让位");
        }
        drag.tab_idx = to;
        state.drag_tab_idx = Some(to);
        state.drag_tab_offset_x = offset;
        state.tab_scroll_x != layout.clamped_scroll_x
    }

    // 交接回执可能晚于新的拖动，按稳定 ID 还原旧画面中的起点。
    fn tab_positions(ctx:&AppContext) -> Vec<(u64,f32)> {
        if motion_timer_ms(ctx.state.motion_level).is_none() {return Vec::new();}
        let (left,_,right,_)=ctx.renderer.tab_strip_rect;
        let layout=luma_ui::tab_bar::compute_tab_strip_layout(right-left,ctx.state.tabs.len(),ctx.state.tab_scroll_x);
        ctx.state.tabs.iter().enumerate().map(|(i,t)| {
            let x=i as f32 * layout.pitch()-layout.clamped_scroll_x+ctx.state.tab_slides.offset(t.id);
            (t.id,x)
        }).collect()
    }

    fn reflow_tabs(ctx:&mut AppContext, positions:Vec<(u64,f32)>, arrival:Option<f32>) {
        if positions.is_empty(){return;}
        let (left,_,right,_)=ctx.renderer.tab_strip_rect;
        let layout=luma_ui::tab_bar::compute_tab_strip_layout(right-left,ctx.state.tabs.len(),ctx.state.tab_scroll_x);
        let old:std::collections::HashMap<_,_>=positions.into_iter().collect();
        for (i,tab) in ctx.state.tabs.iter().enumerate() {
            let to=i as f32*layout.pitch()-layout.clamped_scroll_x;
            let from=old.get(&tab.id).copied().or_else(||arrival.map(|x|
                (x-left-layout.tab_width*0.5).clamp(0.,(right-left-layout.tab_width).max(0.))));
            if let Some(x)=from {ctx.state.tab_slides.release(tab.id,x-to);}
        }
        kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
    }

    fn land_tab(ctx:&mut AppContext) {
        if let Some(idx)=ctx.state.drag_tab_idx.take()
            && let Some(tab)=ctx.state.tabs.get(idx)
            && motion_timer_ms(ctx.state.motion_level).is_some() {
            ctx.state.tab_slides.release(tab.id,ctx.state.drag_tab_offset_x);
            kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
        }
        ctx.state.drag_tab_offset_x = 0.;
    }

    fn build_merge_tab_payload(
        state: &LumaFilesState,
        tab_idx: usize,
        insert_ratio_x: Option<f32>,
    ) -> Option<crate::MergeTabPayload> {
        let tab = state.tabs.get(tab_idx)?;
        Some(crate::MergeTabPayload {
            receipt: None,
            panes:Some([crate::handoff::Snapshot::capture(&tab.left),crate::handoff::Snapshot::capture(&tab.right)]),
            left_path: tab.left.current_path.clone(),
            right_path: tab.right.current_path.clone(),
            dual_pane: tab.dual_pane,
            active_pane: tab.active_pane,
            view_mode: state.pane_view(tab.active()),
            sort_col: state.sort_field,
            sort_asc: state.sort_asc,
            insert_ratio_x,
        })
    }

    fn find_merge_target_window(self_hwnd: HWND, pt: POINT) -> Option<(HWND, RECT)> {
        struct EnumCtx {
            self_hwnd: HWND,
            pt: POINT,
            found: Option<(HWND, RECT)>,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
            if hwnd == ctx.self_hwnd {
                return BOOL(1);
            }
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
                return BOOL(1);
            }
            let mut cls_buf = [0u16; 64];
            let len = unsafe { GetClassNameW(hwnd, &mut cls_buf) };
            if len <= 0 {
                return BOOL(1);
            }
            const EXPECTED: &[u16] = &[
                b'L' as u16, b'u' as u16, b'm' as u16, b'a' as u16, b'F' as u16, b'i' as u16,
                b'l' as u16, b'e' as u16, b's' as u16, b'M' as u16, b'a' as u16, b'i' as u16,
                b'n' as u16, b'W' as u16, b'i' as u16, b'n' as u16, b'd' as u16, b'o' as u16,
                b'w' as u16,
            ];
            if &cls_buf[..len as usize] != EXPECTED {
                return BOOL(1);
            }
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
                return BOOL(1);
            }
            let raw_dpi = unsafe { GetDpiForWindow(hwnd) };
            let dpi = if raw_dpi >= 96 {
                raw_dpi
            } else {
                monitor_work_and_dpi_at(POINT { x: rect.left, y: rect.top }).1
            };
            if crate::point_in_tab_bar_strip(
                ctx.pt.x,
                ctx.pt.y,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                dpi,
            ) {
                ctx.found = Some((hwnd, rect));
                return BOOL(0);
            }
            BOOL(1)
        }
        let mut ctx = EnumCtx {
            self_hwnd,
            pt,
            found: None,
        };
        let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize)) };
        ctx.found
    }

    include!("tab_delivery.rs");

    struct PendingMenu {
        awaiting: bool,
        request: u64,
        session: u64,
        epoch: u64,
        tab: u64,
        pane: PaneId,
        paths: Vec<String>,
        dirs: Vec<bool>,
        started: Instant,
        extended_verbs: bool,
    }

    impl PendingMenu {
        fn valid(&self, state: &LumaFilesState) -> bool {
            self.epoch == crate::shell_ext::current_live_ctx_epoch()
                && state.menu_targets_match(self.session, self.tab, self.pane, self.request, &self.paths)
                && state.menu_target_snapshot().is_none_or(|target| target.files_match_disk())
        }
    }

    struct RightPress {
        pane: PaneId,
        x: f32,
        y: f32,
        is_dir: bool,
        sources: Vec<PathBuf>,
    }

    struct ArchiveDragPrep {
        pane: PaneId,
        source_count: usize,
        started: Instant,
        rx: std::sync::mpsc::Receiver<Result<Vec<(PathBuf, Option<PathBuf>)>, String>>,
    }

    struct AppContext {
        reveal_anchor: Option<(u64, PaneId, String, f32, (f32, f32))>,
        outgoing: Option<OutgoingTab>,
        incoming: Vec<IncomingTab>,
        address_choices: crate::navigation::AddressCycle,
        address_jobs: crate::navigation::AddressJobs,
        search_history: crate::search_expr::History,
        pending_search: Option<(u64, PaneId, u64)>,
        pending_menu: Option<PendingMenu>,
        tag_job: Option<std::sync::mpsc::Receiver<tags::Reply>>,
        zip_dismissed:Vec<crate::engine_worker::win::zip_external::Offer>,
        zip_busy:bool,
        guarded_action:Option<WorkerCmd>,
        batch_edit:Option<crate::daily::RenameSet>,
        tag_edit: Option<tags::Edit>,
        player:Option<crate::playback::Player>,
        view_wheel_remainder: i32,
        hwnd: HWND,
        state: LumaFilesState,
        engine: EngineController,
        renderer: FilesRenderer,
        width: f32,
        height: f32,
        space_down_at: Option<Instant>,
        space_hold_triggered: bool,
        drag_start: Option<(f32, f32, PaneId, Vec<PathBuf>)>,
        archive_drag: Option<ArchiveDragPrep>,
        right_press: Option<RightPress>,
        right_drag_started: Option<Instant>,
        suppress_right_drag_cancel_log: bool,
        pending_collapse_click: Option<(PaneId, String, usize)>,
        marquee_start: Option<MarqueeDrag>,
        scrollbar_drag: Option<(PaneId, f32, f32)>,
        sheet_drag: Option<usize>,
        sidebar_scrollbar_drag: Option<(f32, f32)>,
        before_resize: Option<DetailsColumnWidths>,
        col_resize_drag: Option<(DetailsColKind, f32, f32)>,
        extra_col_resize_drag: Option<(String, f32, f32)>,
        tab_drag: Option<TabDragState>,
        input_text_drag: bool,
        preview_text_drag: bool,
        ime_composing: bool,
        pending_high_surrogate: Option<u16>,
        ctx_menu_hwnd: HWND,
        floating_ctx_hits: Vec<crate::renderer::win::HitRegion>,
        menu_pointer_dirty: bool,
        menu_last_present: Option<Instant>,
        floating_menu_bars: luma_ui::file_menu::FileMenuBars,
        floating_ctx_max_scroll: f32,
        menu_aim: luma_ui::menu_aim::MenuAim,
        // Esc 关闭子菜单后，指针未真正移动前不得因窗口改尺寸产生的鼠标消息重新展开。
        submenu_esc_suppress: Option<(i32, i32)>,
        floating_main_bounds: luma_ui::RectF,
        floating_child_bounds: luma_ui::RectF,
        floating_child_scroll: f32,
        floating_child_max_scroll: f32,
        floating_canvas: Option<LayerCanvas>,
        floating_origin: Option<(i32, i32)>,
        menu_navigation: Vec<(FileSlot, f32)>,
        menu_focus: Option<(FileSlot, HitTarget)>,
        tracking_pointer: bool,
        tracking_menu_pointer: bool,
        floating_ctx_hover: (f32, f32),
        floating_ctx_pressed: Option<(f32, f32)>,
        floating_ctx_armed: Option<HitTarget>,
        floating_ctx_dpi: u32,
        last_anim_tick: Option<Instant>,
        pressed_button: Option<HitTarget>,
        pending_tab_click: Option<usize>,
        pending_row_click: Option<(PaneId, usize)>,
        menu_opened_at: Option<Instant>,
        menu_first_frame_logged: bool,
        // 首帧后补入扩展的展示时刻与目标数量，用于三段性能统计。
        menu_core_logged: bool,
        menu_ext_logged: bool,
        menu_first_rows: usize,
        menu_source: &'static str,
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

    fn check_saved(ctx: &mut AppContext, saved: bool) -> bool {
        if saved && ctx.state.active_popup==ActivePopup::SettingsModal {
            let msg=wm_reload_files_config_id();
            if msg!=0 { unsafe {let _=PostMessageW(Some(HWND_BROADCAST),msg,WPARAM(ctx.hwnd.0 as usize),LPARAM(0));} }
        }
        if !saved {
            tracing::warn!("luma-files preference update failed");
            set_toast(ctx, "保存失败，请检查文件是否可写，重新打开后核对设置");
        }
        saved
    }

    fn persist_menu(ctx: &mut AppContext, change: impl FnOnce(&mut crate::config::ContextMenuConfig)) {
        let result = crate::config::update_context_menu(change);
        if let Some(updated) = result {
            ctx.state.ctx_menu_cfg = updated;
            let msg = wm_reload_files_config_id();
            if msg != 0 {
                unsafe { let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)); }
            }
        } else {
            check_saved(ctx, false);
        }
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
        let request = NEXT_OLE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let started = Instant::now();
        let selection: Vec<file_engine::shell::ShellLocation> = paths
            .iter()
            .cloned()
            .map(file_engine::shell::ShellLocation::Path)
            .collect();
        let ole_ok = file_engine::interop::set_clipboard_files(&selection, is_cut).is_ok();
        if ole_ok {
            tracing::info!(
                "clipboard_set request={} count={} cut={} formats=cf_hdrop,shell_idlist,file_group_descriptor_w,file_contents,preferred_dropeffect ok=true elapsed_ms={}",
                request,
                paths.len(),
                is_cut,
                started.elapsed().as_millis() as u64
            );
            return;
        }
        tracing::info!(
            "clipboard_set request={} count={} cut={} formats=cf_hdrop,shell_idlist,file_group_descriptor_w,file_contents,preferred_dropeffect ok=false fallback=legacy elapsed_ms={}",
            request,
            paths.len(),
            is_cut,
            started.elapsed().as_millis() as u64
        );
        write_files_to_system_clipboard_legacy(hwnd, paths, is_cut);
    }

    fn write_files_to_system_clipboard_legacy(hwnd: HWND, paths: &[PathBuf], is_cut: bool) {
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

    static NEXT_OLE_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    // 绘制只查格式，不读取第三方应用的延迟数据。
    fn advertises_files() -> bool {
        use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
        static FORMATS: std::sync::LazyLock<[u32; 3]> = std::sync::LazyLock::new(|| unsafe {
            [CF_HDROP_ID, RegisterClipboardFormatW(w!("FileGroupDescriptorW")),
                RegisterClipboardFormatW(w!("Shell IDList Array"))]
        });
        FORMATS.iter().any(|&format| format!=0 && unsafe { IsClipboardFormatAvailable(format).is_ok() })
    }

    fn system_clipboard_has_files(hwnd: HWND) -> bool {
        if read_files_from_system_clipboard(hwnd).is_some() {
            return true;
        }
        file_engine::interop::inspect_clipboard()
            .map(|inspection| !inspection.real_paths.is_empty() || inspection.has_virtual)
            .unwrap_or(false)
    }

    struct DropSession {
        request: u64,
        inspection: file_engine::interop::DropInspection,
        real: Vec<PathBuf>,
        dest: Option<(PathBuf, String)>,
        allowed: u32,
        category: &'static str,
        effect: u32,
    }

    #[derive(Default)]
    struct DropTargetState {
        session: Option<DropSession>,
    }

    #[implement(IDropTarget)]
    struct LumaDropTarget {
        state: std::sync::Arc<std::sync::Mutex<DropTargetState>>,
        hwnd: isize,
    }

    impl LumaDropTarget {
        fn new(hwnd: HWND) -> Self {
            Self {
                state: std::sync::Arc::new(std::sync::Mutex::new(DropTargetState::default())),
                hwnd: hwnd.0 as isize,
            }
        }
    }

    thread_local! {
        static OLE_DROP_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    fn ole_drop_client_point(hwnd: isize, pt: &windows::Win32::Foundation::POINTL) -> Option<(f32, f32)> {
        let mut client = POINT { x: pt.x, y: pt.y };
        if unsafe { ScreenToClient(HWND(hwnd as *mut std::ffi::c_void), &mut client) }.as_bool() {
            Some((client.x as f32, client.y as f32))
        } else {
            None
        }
    }

    fn drop_destination_from_hit(ctx: &AppContext, fx: f32, fy: f32) -> Option<(PathBuf, String)> {
        if fx < 0.0 || fy < 0.0 || fx > ctx.width || fy > ctx.height {
            return None;
        }
        let hit = ctx.renderer.hit_test(fx, fy);
        let (dest, label) = match hit {
            Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) => {
                let p = ctx.state.current_tab().pane(pane);
                if let Some(row) = p.entries.get(idx)
                    && row.is_dir
                {
                    (row.full_path.clone(), row.name.clone())
                } else {
                    (PathBuf::from(&p.current_path), p.display_title())
                }
            }
            Some(HitTarget::PaneBlank(pane) | HitTarget::PaneBar(pane)) => {
                let p = ctx.state.current_tab().pane(pane);
                (PathBuf::from(&p.current_path), p.display_title())
            }
            Some(HitTarget::Breadcrumb(path) | HitTarget::SidebarPlace(path))
                if !path.starts_with("shell:") && !ctx.state.quick.config.file(&path) =>
            {
                let lbl = PathBuf::from(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| path.clone());
                (PathBuf::from(path), lbl)
            }
            _ => {
                let p = ctx.state.current_tab().active();
                (PathBuf::from(&p.current_path), p.display_title())
            }
        };
        if zip_target(&dest).is_some(){return Some((dest,label))}
        let lower = dest.to_string_lossy().to_ascii_lowercase();
        if lower.starts_with("shell:") || !dest.is_absolute() || !dest.is_dir() {
            return None;
        }
        Some((dest, label))
    }

    fn drop_filter_sources(mut paths: Vec<PathBuf>, dest_dir: &std::path::Path) -> Vec<PathBuf> {
        paths.retain(|path| {
            if !path.is_absolute() || path.as_os_str().is_empty() {
                return false;
            }
            if path == dest_dir || path.parent() == Some(dest_dir) {
                return false;
            }
            if dest_dir.starts_with(path) {
                return false;
            }
            true
        });
        paths
    }

    fn effect_mask_label(mask: u32) -> String {
        let mut parts = Vec::new();
        if (mask & 1) != 0 {
            parts.push("copy");
        }
        if (mask & 2) != 0 {
            parts.push("move");
        }
        if (mask & 4) != 0 {
            parts.push("link");
        }
        if parts.is_empty() {
            "none".to_string()
        } else {
            parts.join(",")
        }
    }

    fn effect_label(effect: u32) -> &'static str {
        match effect & 7 {
            1 => "copy",
            2 => "move",
            4 => "link",
            _ => "none",
        }
    }

    fn drop_category_label(
        inspection: &file_engine::interop::DropInspection,
        real: &[PathBuf],
    ) -> &'static str {
        if !real.is_empty() {
            "real"
        } else if inspection.has_virtual {
            "virtual"
        } else if inspection.has_url {
            "url"
        } else if inspection.unbacked_shell {
            "unbacked"
        } else if !inspection.real_paths.is_empty() {
            "same_dest"
        } else {
            "empty"
        }
    }

    fn drop_allowed_mask(category: &str, real: &[PathBuf], dest_dir: &std::path::Path) -> u32 {
        if zip_target(dest_dir).is_some(){return u32::from(category=="real"&&!real.is_empty())}
        match category {
            "real" => {
                let mut mask = 1u32;
                let all_exist = real.iter().all(|s| std::fs::symlink_metadata(s).is_ok());
                if all_exist && !real.is_empty() && real.iter().all(|s| same_drive(s, dest_dir)) {
                    mask |= 2;
                }
                if all_exist {
                    mask |= 4;
                }
                mask
            }
            "virtual" => 1,
            _ => 0,
        }
    }

    fn drop_effect_for_keys(allowed: u32, keys: MODIFIERKEYS_FLAGS) -> u32 {
        if allowed == 0 {
            return 0;
        }
        let ctrl = (keys.0 & 8) != 0;
        let shift = (keys.0 & 4) != 0;
        let alt = (keys.0 & 0x20) != 0;
        let desired = match crate::drag_effect(ctrl, shift, alt, (allowed & 2) != 0) {
            DragEffect::Copy => 1u32,
            DragEffect::Move => 2u32,
            DragEffect::Link => 4u32,
        };
        if (allowed & desired) != 0 {
            desired
        } else if (allowed & 1) != 0 {
            1
        } else if (allowed & 2) != 0 {
            2
        } else if (allowed & 4) != 0 {
            4
        } else {
            0
        }
    }

    fn evaluate_drop(
        data: &windows::Win32::System::Com::IDataObject,
        screen_pt: &windows::Win32::Foundation::POINTL,
        keys: MODIFIERKEYS_FLAGS,
        request: u64,
    ) -> DropSession {
        let inspection = file_engine::interop::inspect_drop_data(data);
        let hwnd = OLE_DROP_HWND.with(|c| c.get());
        let dest = ole_drop_client_point(hwnd, screen_pt).and_then(|(x, y)| {
            APP.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let ctx = guard.as_ref()?;
                drop_destination_from_hit(ctx, x, y)
            })
        });
        let real = dest
            .as_ref()
            .map(|(dir, _)| drop_filter_sources(inspection.real_paths.clone(), dir))
            .unwrap_or_default();
        let category = drop_category_label(&inspection, &real);
        let allowed = dest
            .as_ref()
            .map(|(dir, _)| drop_allowed_mask(category, &real, dir))
            .unwrap_or(0);
        let effect = drop_effect_for_keys(allowed, keys);
        DropSession {
            request,
            inspection,
            real,
            dest,
            allowed,
            category,
            effect,
        }
    }

    fn unique_move_target(source: &std::path::Path, dest_dir: &std::path::Path) -> Option<PathBuf> {
        let name = source.file_name()?.to_string_lossy().into_owned();
        let is_dir = source.is_dir();
        let (stem, ext) = if is_dir || !name.contains('.') || name.ends_with('.') {
            (name.clone(), String::new())
        } else {
            let pos = name.rfind('.').unwrap_or(0);
            if pos == 0 {
                (name.clone(), String::new())
            } else {
                (name[..pos].to_string(), name[pos..].to_string())
            }
        };
        for i in 1..=9999u32 {
            let candidate = if i == 1 {
                name.clone()
            } else {
                format!("{stem} ({i}){ext}")
            };
            let path = dest_dir.join(candidate);
            if !path.exists() {
                return Some(path);
            }
        }
        None
    }

    fn unique_link_target(source: &std::path::Path, dest_dir: &std::path::Path) -> Option<PathBuf> {
        let name = source.file_name()?.to_string_lossy();
        if name.is_empty() {
            return None;
        }
        for i in 1..=999u32 {
            let file_name = if i <= 1 {
                format!("{name} - 快捷方式.lnk")
            } else {
                format!("{name} - 快捷方式 ({i}).lnk")
            };
            let path = dest_dir.join(file_name);
            if !path.exists() {
                return Some(path);
            }
        }
        None
    }

    fn create_link_file(source: &std::path::Path, link: &std::path::Path) -> Result<(), i32> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::Interface as _;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        let wide = |p: &std::path::Path| -> Vec<u16> {
            p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
        };
        let shell_link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| e.code().0)?;
        let source_w = wide(source);
        unsafe { shell_link.SetPath(PCWSTR(source_w.as_ptr())) }
            .map_err(|e| e.code().0)?;
        let save: IPersistFile = shell_link.cast().map_err(|e| e.code().0)?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(link)
            .map_err(|e| e.raw_os_error().unwrap_or(-1))?;
        let link_w = wide(link);
        if let Err(e) = unsafe { save.Save(PCWSTR(link_w.as_ptr()), true) } {
            let _ = std::fs::remove_file(link);
            return Err(e.code().0);
        }
        Ok(())
    }

    fn sync_move_files(sources: &[PathBuf], dest_dir: &std::path::Path) -> (usize, usize, i32) {
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut code = 0i32;
        for source in sources {
            let Some(dst) = unique_move_target(source, dest_dir) else {
                code = 80;
                break;
            };
            match std::fs::rename(source, &dst) {
                Ok(()) => moved.push((source.clone(), dst)),
                Err(e) => {
                    code = e.raw_os_error().unwrap_or(-1);
                    break;
                }
            }
        }
        if code == 0 {
            return (moved.len(), 0, 0);
        }
        let count = moved.len();
        let mut rollback_fail = 0usize;
        for (from, to) in moved.iter().rev() {
            if std::fs::rename(to, from).is_err() {
                rollback_fail += 1;
            }
        }
        (count - rollback_fail, rollback_fail, code)
    }

    fn sync_create_links(sources: &[PathBuf], dest_dir: &std::path::Path) -> (usize, usize, i32) {
        let mut created = 0usize;
        let mut failed = 0usize;
        let mut code = 0i32;
        for source in sources {
            let Some(link) = unique_link_target(source, dest_dir) else {
                failed += 1;
                code = 80;
                continue;
            };
            match create_link_file(source, &link) {
                Ok(()) => created += 1,
                Err(c) => {
                    failed += 1;
                    code = c;
                }
            }
        }
        (created, failed, code)
    }

    fn refresh_panes_at_dir(ctx: &mut AppContext, target: &std::path::Path) {
        let key = normalize_path_key(&target.to_string_lossy());
        let mut jobs: Vec<(u64, PaneId, String)> = Vec::new();
        for tab in &ctx.state.tabs {
            for pane in [PaneId::Left, PaneId::Right] {
                if pane == PaneId::Right && !tab.dual_pane {
                    continue;
                }
                let view=tab.pane(pane);
                let current = &view.current_path;
                if crate::state::gallery_page(current).is_some()
                    && (view.pending_navigation || view.loading || view.search_active || view.handoff.is_some()) {continue}
                if normalize_path_key(current) == key {
                    jobs.push((tab.id, pane, current.clone()));
                }
            }
        }
        refresh_listings(ctx, jobs);
    }

    fn refresh_listings(ctx: &mut AppContext, jobs: Vec<(u64, PaneId, String)>) {
        for (tab_id, pane, path) in jobs {
            let req_gen = ctx.state.next_req_gen;
            ctx.state.next_req_gen += 1;
            if let Some(tab) = ctx.state.tabs.iter_mut().find(|t| t.id == tab_id) {
                let p = tab.pane_mut(pane);
                p.active_request_id = req_gen;
                p.size_requests.clear();
            }
            ctx.engine.send(WorkerCmd::Navigate {
                tab_id,
                req_gen,
                pane,
                path,
                select_file: None,
            });
        }
    }

    fn spawn_virtual_import(
        ctx: &mut AppContext,
        handle: file_engine::interop::DropDataHandle,
        dest: PathBuf,
        request: u64,
        category: &'static str,
    ) -> bool {
        if !dest.is_absolute() || !dest.is_dir() {
            tracing::info!(
                "virtual_import_schedule request={request} category={category} ok=false code=3"
            );
            return false;
        }
        let sink = ctx.engine.event_handle();
        let dest_for_thread = dest.clone();
        tracing::info!("virtual_import_schedule request={request} category={category} ok=true");
        let spawned = std::thread::Builder::new()
            .name("luma-files-ole-import".to_string())
            .spawn(move || {
                let report = handle.import_virtual_files(dest_for_thread.clone(), request);
                sink.send(WorkerEvent::VirtualImportDone {
                    request,
                    dest_dir: dest_for_thread,
                    report,
                });
            });
        if spawned.is_err() {
            tracing::info!(
                "virtual_import_schedule request={request} category={category} ok=false code=4"
            );
            return false;
        }
        true
    }

    fn paste_virtual_clipboard(ctx: &mut AppContext, dest_dir: PathBuf) -> bool {
        let request = NEXT_OLE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let started = Instant::now();
        match file_engine::interop::marshal_clipboard_data() {
            Ok(handle) => {
                let ok = spawn_virtual_import(ctx, handle, dest_dir, request, "clipboard_virtual");
                tracing::info!(
                    "clipboard_paste request={request} category=virtual ok={ok} elapsed_ms={}",
                    started.elapsed().as_millis() as u64
                );
                if ok {
                    set_toast(ctx, "正在导入剪贴板中的虚拟文件…");
                } else {
                    set_toast(ctx, "剪贴板虚拟文件无法导入。");
                }
                ok
            }
            Err(_) => {
                tracing::info!(
                    "clipboard_paste request={request} category=virtual ok=false elapsed_ms={}",
                    started.elapsed().as_millis() as u64
                );
                set_toast(ctx, "无法读取剪贴板中的虚拟文件。");
                false
            }
        }
    }

    impl IDropTarget_Impl for LumaDropTarget_Impl {
        fn DragEnter(
            &self,
            pdataobj: windows::core::Ref<windows::Win32::System::Com::IDataObject>,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &windows::Win32::Foundation::POINTL,
            pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows::core::Result<()> {
            let request = NEXT_OLE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(data) = pdataobj.as_ref() else {
                if !pdweffect.is_null() {
                    unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
                }
                return Ok(());
            };
            OLE_DROP_HWND.with(|c| c.set(self.hwnd));
            let session = evaluate_drop(data, pt, grfkeystate, request);
            if !pdweffect.is_null() {
                unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(session.effect) };
            }
            tracing::info!(
                "ole_drag request={request} category={} count={} allowed={} effect={}",
                session.category,
                session.real.len().max(if session.inspection.has_virtual { 1 } else { 0 }),
                effect_mask_label(session.allowed),
                effect_label(session.effect)
            );
            if let Ok(mut state) = self.state.lock() {
                state.session = Some(session);
            }
            Ok(())
        }

        fn DragOver(
            &self,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &windows::Win32::Foundation::POINTL,
            pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows::core::Result<()> {
            let mut effect = 0u32;
            if let Ok(mut state) = self.state.lock()
                && let Some(session) = state.session.as_mut()
            {
                OLE_DROP_HWND.with(|c| c.set(self.hwnd));
                let dest = ole_drop_client_point(self.hwnd, pt).and_then(|(x, y)| {
                    APP.with(|cell| {
                        let guard = cell.try_borrow().ok()?;
                        let ctx = guard.as_ref()?;
                        drop_destination_from_hit(ctx, x, y)
                    })
                });
                let real = dest
                    .as_ref()
                    .map(|(dir, _)| drop_filter_sources(session.inspection.real_paths.clone(), dir))
                    .unwrap_or_default();
                let category = drop_category_label(&session.inspection, &real);
                let allowed = dest
                    .as_ref()
                    .map(|(dir, _)| drop_allowed_mask(category, &real, dir))
                    .unwrap_or(0);
                session.real = real;
                session.dest = dest;
                session.category = category;
                session.allowed = allowed;
                session.effect = drop_effect_for_keys(allowed, grfkeystate);
                effect = session.effect;
                tracing::info!(
                    "ole_drag_over request={} dest={:?} category={} allowed={} effect={}",
                    session.request,
                    session.dest.as_ref().map(|(d, _)| d.to_string_lossy().into_owned()),
                    session.category,
                    effect_mask_label(session.allowed),
                    effect_label(effect)
                );
            }
            if !pdweffect.is_null() {
                unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(effect) };
            }
            Ok(())
        }

        fn DragLeave(&self) -> windows::core::Result<()> {
            if let Ok(mut state) = self.state.lock()
                && let Some(session) = state.session.take()
            {
                tracing::info!(
                    "ole_drag_leave request={} category={} effect={}",
                    session.request,
                    session.category,
                    effect_label(session.effect)
                );
            }
            Ok(())
        }

        fn Drop(
            &self,
            pdataobj: windows::core::Ref<windows::Win32::System::Com::IDataObject>,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &windows::Win32::Foundation::POINTL,
            pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows::core::Result<()> {
            let started = Instant::now();
            if !pdweffect.is_null() {
                unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
            }
            let Some(data) = pdataobj.as_ref() else {
                tracing::info!(
                    "ole_drop request=0 category=empty count=0 allowed=none effect=none accepted=false code=-1 elapsed_ms={}",
                    started.elapsed().as_millis() as u64
                );
                return Ok(());
            };
            OLE_DROP_HWND.with(|c| c.set(self.hwnd));
            let stored = self.state.lock().ok().and_then(|mut state| state.session.take());
            let session = match stored {
                Some(session) => session,
                None => {
                    let request =
                        NEXT_OLE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    evaluate_drop(data, pt, grfkeystate, request)
                }
            };
            let dest = session.dest.clone();
            let effect = session.effect;
            let real = session.real.clone();
            let count = real.len().max(if session.inspection.has_virtual { 1 } else { 0 });
            let allowed_label = effect_mask_label(session.allowed);
            let category = session.category;
            let request = session.request;
            if dest.is_none() || effect == 0 {
                tracing::info!(
                    "ole_drop request={request} category={category} count={count} allowed={allowed_label} effect=none accepted=false code=3 elapsed_ms={}",
                    started.elapsed().as_millis() as u64
                );
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        if category == "url" {
                            set_toast(ctx, "暂不支持拖入网页链接，请先下载或复制文件。");
                        } else if category == "unbacked" || category == "empty" {
                            set_toast(ctx, "拖放内容不包含可导入的本地文件。");
                        }
                    }
                });
                return Ok(());
            }
            let (dest_dir, dest_label) = dest.unwrap();
            match (category, effect) {
                ("real", 2) => {
                    let (moved, rollback_fail, code) = sync_move_files(&real, &dest_dir);
                    let mut reported = 0u32;
                    let accepted;
                    let mut degraded_copy = false;
                    if rollback_fail == 0 && code == 0 && moved == real.len() {
                        reported = 2;
                        accepted = true;
                        tracing::info!(
                            "ole_move request={request} count={} moved={moved} rolled_back=0 code=0 elapsed_ms={}",
                            real.len(),
                            started.elapsed().as_millis() as u64
                        );
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                                set_toast(ctx, format!("已移动 {moved} 个项目到 {dest_label}"));
                                refresh_panes_at_dir(ctx, &dest_dir);
                            }
                        });
                    } else if rollback_fail == 0 {
                        tracing::info!(
                            "ole_move request={request} count={} moved=0 rolled_back={moved} code={code} elapsed_ms={} fallback=copy",
                            real.len(),
                            started.elapsed().as_millis() as u64
                        );
                        degraded_copy = true;
                        accepted = false;
                    } else {
                        tracing::info!(
                            "ole_move request={request} count={} moved={moved} rolled_back={rollback_fail} code={code} elapsed_ms={}",
                            real.len(),
                            started.elapsed().as_millis() as u64
                        );
                        accepted = false;
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                                set_toast(ctx, format!("移动失败，且有 {rollback_fail} 项无法回滚，请检查目标文件夹。"));
                                refresh_panes_at_dir(ctx, &dest_dir);
                            }
                        });
                    }
                    if degraded_copy {
                        let ok = APP.with(|cell| {
                            let Ok(mut guard) = cell.try_borrow_mut() else { return false };
                            let Some(ctx) = guard.as_mut() else { return false };
                            start_copy_or_move(ctx, real.clone(), dest_dir.clone(), false)
                        });
                        if ok {
                            reported = 1;
                            tracing::info!(
                                "ole_drop request={request} category=real count={} allowed={allowed_label} effect=copy accepted=true code=0 elapsed_ms={}",
                                real.len(),
                                started.elapsed().as_millis() as u64
                            );
                        } else {
                            tracing::info!(
                                "ole_drop request={request} category=real count={} allowed={allowed_label} effect=none accepted=false code=1 elapsed_ms={}",
                                real.len(),
                                started.elapsed().as_millis() as u64
                            );
                        }
                    } else {
                        tracing::info!(
                            "ole_drop request={request} category=real count={} allowed={allowed_label} effect={} accepted={accepted} code={} elapsed_ms={}",
                            real.len(),
                            effect_label(reported),
                            if accepted { 0 } else { code },
                            started.elapsed().as_millis() as u64
                        );
                    }
                    if !pdweffect.is_null() {
                        unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(reported) };
                    }
                }
                ("real", 4) => {
                    let (created, failed, code) = sync_create_links(&real, &dest_dir);
                    let reported = if created > 0 { 4u32 } else { 0u32 };
                    let accepted = created > 0;
                    tracing::info!(
                        "ole_drop request={request} category=real count={} allowed={allowed_label} effect=link created={created} failed={failed} accepted={accepted} code={code} elapsed_ms={}",
                        real.len(),
                        started.elapsed().as_millis() as u64
                    );
                    if !pdweffect.is_null() {
                        unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(reported) };
                    }
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            if failed == 0 {
                                set_toast(ctx, format!("已在 {dest_label} 创建 {created} 个快捷方式"));
                            } else {
                                set_toast(ctx, format!("已创建 {created} 个快捷方式，{failed} 个失败"));
                            }
                            refresh_panes_at_dir(ctx, &dest_dir);
                        }
                    });
                }
                ("real", 1) => {
                    let ok = APP.with(|cell| {
                        let Ok(mut guard) = cell.try_borrow_mut() else { return false };
                        let Some(ctx) = guard.as_mut() else { return false };
                        let ok = start_copy_or_move(ctx, real.clone(), dest_dir.clone(), false);
                        if ok && zip_target(&dest_dir).is_none(){
                            set_toast(
                                ctx,
                                format!("正在复制 {} 个外部项目到 {dest_label}", real.len()),
                            );
                        }
                        ok
                    });
                    let reported = if ok { 1u32 } else { 0u32 };
                    tracing::info!(
                        "ole_drop request={request} category=real count={} allowed={allowed_label} effect=copy accepted={ok} code={} elapsed_ms={}",
                        real.len(),
                        if ok { 0 } else { 1 },
                        started.elapsed().as_millis() as u64
                    );
                    if !pdweffect.is_null() {
                        unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(reported) };
                    }
                }
                ("virtual", 1) => {
                    let handle = file_engine::interop::marshal_drop_data(data);
                    let mut accepted = false;
                    let mut code = 0i32;
                    match handle {
                        Ok(handle) => {
                            accepted = APP.with(|cell| {
                                let Ok(mut guard) = cell.try_borrow_mut() else { return false };
                                let Some(ctx) = guard.as_mut() else { return false };
                                let ok = spawn_virtual_import(
                                    ctx,
                                    handle,
                                    dest_dir.clone(),
                                    request,
                                    "attachment",
                                );
                                if ok {
                                    set_toast(ctx, "正在导入外部附件…");
                                } else {
                                    set_toast(ctx, "无法启动附件导入。");
                                }
                                ok
                            });
                            if !accepted {
                                code = 4;
                            }
                        }
                        Err(_) => {
                            code = 1;
                            APP.with(|cell| {
                                if let Ok(mut guard) = cell.try_borrow_mut()
                                    && let Some(ctx) = guard.as_mut()
                                {
                                    set_toast(ctx, "无法读取外部附件数据。");
                                }
                            });
                        }
                    }
                    let reported = if accepted { 1u32 } else { 0u32 };
                    tracing::info!(
                        "ole_drop request={request} category=virtual count=1 allowed=copy effect=copy accepted={accepted} code={code} elapsed_ms={}",
                        started.elapsed().as_millis() as u64
                    );
                    if !pdweffect.is_null() {
                        unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT(reported) };
                    }
                }
                _ => {
                    tracing::info!(
                        "ole_drop request={request} category={category} count={count} allowed={allowed_label} effect=none accepted=false code=3 elapsed_ms={}",
                        started.elapsed().as_millis() as u64
                    );
                }
            }
            Ok(())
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

    fn handle_preview_shortcut(hwnd: HWND, key: WPARAM, flags: LPARAM) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN};
        if key.0 != 0x50 { return false; }
        let win = unsafe { GetKeyState(VK_LWIN.0 as i32) < 0 || GetKeyState(VK_RWIN.0 as i32) < 0 };
        APP.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else { return false };
            let Some(ctx) = guard.as_mut() else { return false };
            if hwnd != ctx.hwnd { return false; }
            let modal = ctx.state.active_popup != ActivePopup::None
                || ctx.state.conflict_dialog.is_visible() || ctx.preview_text_drag;
            let Some(toggle) = super::preview_shortcut(key.0, is_alt_down() || flags.0 & (1 << 29) != 0,
                is_ctrl_down() || win, flags.0 & (1 << 30) != 0,
                ctx.state.input_focus, ctx.ime_composing, modal) else { return false };
            if toggle {
                dispatch_hit_target(ctx, if is_shift_down() { HitTarget::BtnToggleDetails } else { HitTarget::BtnTogglePreview }, 0., 0.);
                tracing::debug!(target:"luma_files::preview", open=ctx.state.preview_open, "切换预览窗格");
                repaint(hwnd);
            }
            true
        })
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

    pub(crate) fn is_valid_right_drag_destination(sources: &[PathBuf], dest_dir: &std::path::Path) -> bool {
        if !dest_dir.is_absolute() || !dest_dir.is_dir() {
            return false;
        }
        let dest_norm = normalize_path_key(&dest_dir.to_string_lossy());
        if dest_norm.is_empty() {
            return false;
        }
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
            if src_norm.is_empty() || src_norm == dest_norm {
                return false;
            }
            if dest_norm.starts_with(&format!("{src_norm}\\")) {
                return false;
            }
        }
        true
    }

    fn resolve_right_drag_target(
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
            Some(HitTarget::PaneBlank(pane)) | Some(HitTarget::PaneBar(pane)) => {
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
            Some(HitTarget::AddressBar) => {
                if ctx.state.editing_address() {
                    let raw = ctx.state.address_input.text.trim().trim_matches('"');
                    let path = PathBuf::from(raw);
                    (path.is_absolute() && path.is_dir()).then(|| {
                        let lbl = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| raw.to_string());
                        (path, lbl)
                    })
                } else {
                    let p = ctx.state.current_tab().active();
                    let path = PathBuf::from(&p.current_path);
                    (!p.current_path.to_ascii_lowercase().starts_with("shell:") && path.is_dir())
                        .then(|| (path, p.display_title()))
                }
            }
            _ => None,
        };
        if let Some((dest, lbl)) = candidate
            && is_valid_right_drag_destination(sources, &dest)
        {
            (Some(dest), Some(lbl))
        } else {
            (None, None)
        }
    }

    fn open_right_drag_menu(
        ctx: &mut AppContext,
        x: i32,
        y: i32,
        pane: PaneId,
        dest_dir: String,
        dest_label: String,
        sources: Vec<PathBuf>,
        default: DragEffect,
        allow_move: bool,
    ) {
        cancel_menu_request(ctx);
        reset_overlay(ctx);
        let session = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
        ctx.state.ctx_menu_session_id = session;
        ctx.state.active_popup = ActivePopup::RightDragMenu {
            x,
            y,
            pane,
            dest_dir,
            dest_label,
            sources,
            default,
            allow_move,
        };
        ctx.state.closing_ctx_menu = false;
        ctx.menu_opened_at = Some(Instant::now());
        ctx.menu_first_frame_logged = false;
        ctx.menu_core_logged = false;
        ctx.menu_ext_logged = false;
        ctx.menu_first_rows = 0;
        ctx.menu_source = "right_drag";
        ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
        if let Some(ms) = motion_timer_ms(ctx.state.motion_level) {
            ctx.state.ctx_menu_anim.step(ms as f32 / 1000.);
        }
        ctx.last_anim_tick = Some(Instant::now());
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        let count = match &ctx.state.active_popup {
            ActivePopup::RightDragMenu { sources, .. } => sources.len(),
            _ => 0,
        };
        let elapsed_ms = ctx.right_drag_started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        tracing::info!(
            "right_drag_menu request={session} count={count} default={} allow_move={allow_move} elapsed_ms={elapsed_ms}",
            default.as_str()
        );
    }

    fn parse_initial_args() -> (String, Option<String>, Option<(i32, i32)>, Option<String>) {
        let fallback_dir =
            std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string());
        crate::parse_initial_args_from(std::env::args().skip(1), fallback_dir)
    }

    #[test]
    #[ignore = "VMware 客机手动驱动，模拟设备序号，不执行文件操作"]
    fn guest_device_footer() {
        assert!(std::env::var_os("LUMA_OPS_LAB").is_some());
        run();
    }

    #[test]
    #[ignore = "VMware 客机双任务测试，不读写云文件或设备"]
    fn guest_parallel_footer() {
        assert!(std::env::var_os("LUMA_OPS_LAB").is_some());
        run();
    }

    pub fn run() {
        let raw_args: Vec<String> = std::env::args().collect();
        let folder_options=raw_args.get(1).is_some_and(|a|a=="--folder-options");
        if folder_options && wm_folder_options()!=0 {
            unsafe {
                if let Ok(other)=windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("LumaFilesMainWindow"),None)
                    && PostMessageW(Some(other),wm_folder_options(),WPARAM(0),LPARAM(0)).is_ok() {
                    if IsIconic(other).as_bool(){let _=ShowWindow(other,SW_RESTORE);}
                    let _=SetForegroundWindow(other);
                    return;
                }
            }
        }
        if raw_args.iter().skip(1).any(|a| a == "--daemon") {
            crate::index_daemon::run_daemon();
            return;
        }
        if raw_args.get(1).is_some_and(|a| a.eq_ignore_ascii_case("cli")) {
            let code = crate::index_daemon::run_cli(&raw_args[2..]);
            std::process::exit(code);
        }
        // 验收时可由 LUMA_MENU_LOG_FILE 把菜单日志单独落盘；未设置时保持控制台输出。
        if let Some(path) = std::env::var_os("LUMA_MENU_LOG_FILE") {
            let filter = tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("luma_files::menu=debug"));
            let writer = std::fs::OpenOptions::new().create(true).append(true).open(path)
                .map(tracing_subscriber::fmt::writer::BoxMakeWriter::new)
                .unwrap_or_else(|_| tracing_subscriber::fmt::writer::BoxMakeWriter::new(std::io::stderr));
            let _ = tracing_subscriber::fmt().with_target(false).with_writer(writer).with_env_filter(filter).try_init();
        } else {
            let _ = tracing_subscriber::fmt().with_target(false).try_init();
        }
        crate::engine_worker::init_archive_cache_lifecycle();
        // Ensure resident background MFT+USN index daemon is active even when launched standalone.
        std::thread::spawn(crate::index_daemon::ensure_daemon_running);
        let detached=if raw_args.iter().any(|s|s=="--tab-stdin"){
            use std::io::Read;
            serde_json::from_reader::<_,crate::MergeTabPayload>(std::io::stdin().take(crate::handoff::LIMIT as u64+1)).ok()
        }else{None};
        let (initial_path, select_file, init_pos, dual_right) = parse_initial_args();
        if crate::should_forward_to_native_explorer(&initial_path) {
            let arg = if initial_path.starts_with("::{") {
                format!("shell:{initial_path}")
            } else {
                initial_path.clone()
            };
            let _ = std::process::Command::new(r"C:\Windows\explorer.exe")
                .arg(arg)
                .spawn();
            return;
        }

        unsafe {
            let ole_ok = OleInitialize(None).is_ok();
            let _ = SetCurrentProcessExplicitAppUserModelID(w!("LumaShell.Files"));
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("LumaFilesMainWindow");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hIcon: luma_ui::application_icon().unwrap_or_default(),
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
                // 播放器是子窗口，父级刷新列表时不能覆盖暂停画面。
                WS_OVERLAPPEDWINDOW | windows::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN,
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
            let drop_target: IDropTarget = LumaDropTarget::new(hwnd).into();
            let drag_drop_ok = RegisterDragDrop(hwnd, &drop_target).is_ok();
            tracing::info!("ole_drop_target registered={drag_drop_ok}");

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
            let menu_dpi = MenuDpi::enter();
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

            drop(menu_dpi);
            luma_ui::set_window_icons(hwnd);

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
            crate::appearance::reload();
            let cfg = load_config();
            let has_open_cli = std::env::args().skip(1).any(|a| a == "--open" || a == "--select" || !a.starts_with("--"));
            let initial_path = match (has_open_cli, cfg.startup) {
                (false,1) => "shell:ThisPc".to_owned(),
                (false,2) => "shell:Home".to_owned(),
                _ => initial_path,
            };
            let mut state = LumaFilesState::new(initial_path.clone());
            if let Some(ref right_p) = dual_right {
                state.tabs[0].dual_pane = true;
                state.tabs[0].right.current_path = right_p.clone();
                state.tabs[0].right.active_template = detect_folder_template(&right_p, &[]);
                state.tabs[0].right.start_loading();
                let generation = state.next_req_gen;
                state.next_req_gen += 1;
                state.tabs[0].right.active_request_id = generation;
                engine.send(WorkerCmd::Navigate {
                    tab_id: state.tabs[0].id,
                    req_gen: generation,
                    pane: PaneId::Right,
                    path: right_p.clone(),
                    select_file: None,
                });
            } else if !has_open_cli && cfg.startup == 0 && cfg.restore_tabs_on_startup && !cfg.saved_tabs.is_empty() {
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
                    {
                        let rp_pane = state.current_tab_mut().pane_mut(PaneId::Right);
                        rp_pane.active_request_id = rgen;
                        rp_pane.start_loading();
                    }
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
        state.folder_templates = fv_store.templates;
        state.template_views = fv_store.template_views;
        state.layouts.dirs = fv_store.layouts;
        state.layouts.templates = fv_store.layouts_by_type;
        state.quick.config = fv_store.quick;
        state.item_aliases = fv_store.aliases;
            sync_os_reduce_motion(None);
            state.show_nav_pane = cfg.show_nav_pane;
            state.compact_rows = cfg.compact_rows;
            state.show_checkboxes = cfg.show_checkboxes;
            state.single_click=cfg.single_click; state.hover_select=cfg.hover_select; state.hide_recent = cfg.hide_recent;
            state.icons_only = cfg.icons_only;
            state.show_extensions = cfg.show_extensions;
            state.show_hidden = cfg.show_hidden;
            state.show_system = cfg.show_system;
            state.preview_open = cfg.preview_open;
            state.details_mode = cfg.details_mode;
            state.startup = cfg.startup.min(2);
            state.restore_tabs=cfg.restore_tabs_on_startup;
            state.visible_cols = cfg.visible_cols;
            state.col_widths = cfg.col_widths;
            state.col_widths.migrate_legacy_defaults();
            state.extra_columns = cfg.extra_columns;
            state.column_order = cfg.column_order;
            state.extra_col_widths = cfg.extra_col_widths;
            state.recursive_folder_sizes = cfg.recursive_folder_sizes;
            state.group_by = cfg.group_by;
            state.layouts.defaults=Some(crate::daily::Layout::capture(&state));
            state.motion_level = cfg.motion_level;
            shell_core::anim::set_global_motion_level(cfg.motion_level as u8);
            tracing::debug!(target: "luma_files::reveal", level = shell_core::anim::effective_motion_level(),
                enabled = luma_ui::current_motion_budget().allows_reveal_highlight, "文件悬浮光效");
            state.ctx_menu_cfg = cfg.context_menu;
            state.shell_ext_catalog = scan_menu_catalog();
            state.default_view = cfg.default_view;
            state.open_with_grid = cfg.open_with_grid;
            state.snap_all_ui_anims();
            if folder_options {state.open_popup(ActivePopup::SettingsModal);}
            if let Some(err_msg) = pdf_deploy_err {
                state.toast_message = Some(err_msg);
            }
            state.is_maximized = IsZoomed(hwnd).as_bool();

            engine.send(WorkerCmd::SetListFilters {
                include_hidden: state.show_hidden,
                include_system: state.show_system,
            });
            let init_tab_id = state.current_tab().id;
            let init_gen = state.next_req_gen;
            state.next_req_gen += 1;
            {
                let lp_pane = state.current_tab_mut().pane_mut(PaneId::Left);
                lp_pane.active_request_id = init_gen;
                lp_pane.start_loading();
            }
            let init_left_path = state.current_tab().left.current_path.clone();
            engine.send(WorkerCmd::Navigate {
                tab_id: init_tab_id,
                req_gen: init_gen,
                pane: PaneId::Left,
                path: init_left_path,
                select_file,
            });
            arm_loading_watchdog(hwnd);

            APP.with(|cell| {
                *cell.borrow_mut() = Some(AppContext {
                    reveal_anchor: None,
                    outgoing: None, incoming: Vec::new(),
                    address_choices: Default::default(),
                    address_jobs: Default::default(),
                    search_history: Default::default(),
                    pending_search: None,
                    hwnd,
                    state,
                    engine,
                    renderer,
                    width: w as f32,
                    height: h as f32,
                    space_down_at: None,
                    space_hold_triggered: false,
                    drag_start: None,
                    archive_drag: None,
                    right_press: None,
                    right_drag_started: None,
                    suppress_right_drag_cancel_log: false,
                    pending_collapse_click: None,
                    marquee_start: None,
                    scrollbar_drag: None,
                    sheet_drag: None,
                    sidebar_scrollbar_drag: None,
                    before_resize: None,
                    col_resize_drag: None,
                    extra_col_resize_drag: None,
                    tab_drag: None,
                    input_text_drag: false,
                    preview_text_drag: false,
                    ime_composing: false,
                    pending_high_surrogate: None,
                    ctx_menu_hwnd,
                    pending_menu: None,
                    tag_job: None,
                    zip_dismissed:vec![],
                            zip_busy:false,
                            guarded_action:None,
                    batch_edit:None,
                    tag_edit: None,
                    player:None,
                    view_wheel_remainder: 0,
                    floating_ctx_hits: Vec::new(),
                    menu_pointer_dirty: false,
                    menu_last_present: None,
                    floating_menu_bars: Default::default(),
                    floating_ctx_max_scroll: 0.0,
                    menu_aim: Default::default(),
                    submenu_esc_suppress: None,
                    floating_main_bounds: Default::default(),
                    floating_child_bounds: Default::default(),
                    floating_child_scroll: 0.,
                    floating_child_max_scroll: 0.,
                    floating_canvas: None,
                    floating_origin: None,
                    menu_navigation: Vec::new(),
                    menu_focus: None,
                    tracking_pointer: false,
                    tracking_menu_pointer: false,
                    floating_ctx_hover: (-1.0, -1.0),
                    floating_ctx_pressed: None,
                    floating_ctx_armed: None,
                    floating_ctx_dpi: 96,
                    last_anim_tick: None,
                    pressed_button: None,
                    pending_tab_click: None,
                    pending_row_click: None,
                    menu_opened_at: None,
                    menu_first_frame_logged: true,
                    menu_core_logged: true,
                    menu_ext_logged: true,
                    menu_first_rows: 0,
                    menu_source: "",
                });
                if let Some(ctx) = cell.borrow_mut().as_mut() {
                    schedule_zip_check(ctx.hwnd);
                    submit_tags(ctx, None);
                    if let Some(payload)=detached {resume_tab(ctx,payload);}
                }
            });
            APP.with(|cell| {
                if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() {
                    DRAG_CAPSULE.with(|dc| {
                        *dc.borrow_mut() = Some(DragCapsuleCtx {
                            hwnd: drag_capsule_hwnd,
                            d2d_factory: ctx.renderer.d2d_factory().clone(),
                            font_center: ctx.renderer.drag_font().clone(),
                            label: String::new(),
                            is_copy: false,
                            visible: false,
                            ole_drag_active: false,
                            ole_sources: Vec::new(),
                            ole_src_pane: PaneId::Left,
                            pendulum: Default::default(),
                            canvas: None, tab_hint:false, exit:None,
                            last_cursor_x: None,
                            last_tick: Instant::now(),
                        });
                    });
                }
            });

            #[cfg(test)]
            if raw_args.iter().any(|v| v == "guest_device_footer" || v == "guest_parallel_footer") {
                APP.with(|cell| {
                    let mut guard = cell.borrow_mut();
                    let ctx = guard.as_mut().unwrap();
                    use std::time::Duration;
                    if raw_args.iter().any(|v| v == "guest_parallel_footer") {
                        let cloud = crate::cloud::Task::new(crate::cloud::Action::Download, 12);
                        cloud.submit();
                        ctx.state.cloud_task.0 = std::sync::Arc::downgrade(&cloud);
                        std::thread::spawn(move || cloud.simulate_wait());
                    }
                    let task = ctx.state.device_task.begin(12, false).unwrap();
                    start_device_progress(hwnd, &task);
                    std::thread::spawn(move || {
                        for _ in 0..12 {
                            task.checked();
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        task.dispatch();
                        for i in 1..=12 {
                            if task.cancelled() { break; }
                            task.current.store(i, std::sync::atomic::Ordering::Release);
                            std::thread::sleep(Duration::from_millis(900));
                        }
                        println!("footer_cancelled={}", task.cancelled());
                        std::thread::sleep(Duration::from_millis(900));
                    });
                });
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = InvalidateRect(Some(hwnd), None, false);


            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                // 先处理快捷键，避免额外生成系统字符消息。
                if msg.message == WM_SYSKEYDOWN && handle_preview_shortcut(msg.hwnd, msg.wParam, msg.lParam) {
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            crate::engine_worker::wait_exit_archive_cache_cleanup();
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

    fn scan_menu_catalog() -> crate::shell_ext::ShellExtCatalog {
        let catalog = crate::shell_ext::scan_catalog();
        let snapshot = catalog.clone();
        let _ = std::thread::Builder::new().name("luma-menu-options".into()).spawn(move || {
            crate::shell_ext::prewarm_common_shell_ext_buckets();
            crate::shell_ext::warm_menu_icons();
            for (scope, pool) in [("bg", snapshot.background), ("dir", snapshot.directory),
                ("file", snapshot.file), ("drive", snapshot.drive)] {
                crate::shell_ext::publish_options(scope, &pool);
            }
        });
        catalog
    }

    fn cancel_menu_request(ctx: &mut AppContext) {
        ctx.pending_menu = None;
    }

    fn finish_menu(ctx: &mut AppContext, session: u64) {
        let Some(req) = ctx.pending_menu.as_mut() else { return };
        if req.session != session || !req.awaiting { return; }
        req.awaiting = false;
        if !req.valid(&ctx.state) {
            tracing::debug!(target: "luma_files::menu", session, discard = "target_changed", elapsed_us = req.started.elapsed().as_micros() as u64, "files menu tail");
            return;
        }
        let (reply, complete) = crate::shell_ext::menu_snapshot(&req.paths, &req.dirs, false, req.extended_verbs);
        req.awaiting = !complete;
        let Some(items) = reply
            else {
                tracing::debug!(target: "luma_files::menu", session, discard = "cache_miss", elapsed_us = req.started.elapsed().as_micros() as u64, "files menu tail");
                return;
            };
        let scope = crate::shell_ext::menu_scope(&req.paths, &req.dirs);
        let unlocked = ctx.floating_ctx_hover == (-1., -1.) && ctx.floating_ctx_pressed.is_none()
            && ctx.menu_focus.is_none() && ctx.state.current_submenu().is_none()
            && !ctx.floating_menu_bars.dragging();
        let added = if complete && unlocked && !items.is_empty() {
            ctx.state.begin_menu_extensions(scope, items)
        } else {
            ctx.state.merge_live_extensions(scope, items, unlocked)
        };
        tracing::debug!(target: "luma_files::menu", session, added, elapsed_us = req.started.elapsed().as_micros() as u64, "files menu tail");
    }

    fn warm_active_selection(ctx: &AppContext) {
        if let Some((paths, dirs)) = ctx.state.menu_selection(None) {
            crate::shell_ext::prewarm_selection(paths, dirs);
        }
    }

    fn open_file_menu(ctx: &mut AppContext, pane: PaneId, x: i32, y: i32, primary_dir: bool, modifiers: u8) {
        prepare_file_menu(ctx, pane, x, y, primary_dir, modifiers);
        // 命中缓存且系统关闭动画时，没有后续回调可代绘首帧。
        sync_floating_ctx_menu(ctx);
    }

    fn prepare_file_menu(ctx: &mut AppContext, pane: PaneId, x: i32, y: i32, primary_dir: bool, modifiers: u8) {
        let classic_menu = modifiers & 2 != 0;
        let started = Instant::now();
        // 测试环境可逐次清空上下文缓存以采集冷缓存首帧数据。
        if std::env::var("LUMA_MENU_BENCH_COLD").ok().as_deref() == Some("1") {
            crate::shell_ext::invalidate_live_context_menu_cache();
        }
        ctx.menu_opened_at = Some(started);
        ctx.menu_first_frame_logged = false;
        ctx.menu_core_logged = false;
        ctx.menu_ext_logged = false;
        ctx.menu_first_rows = 0;
        ctx.menu_source = "item";
        crate::shell_ext::cancel_hover_prewarm();
        cancel_menu_request(ctx);
        let session = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
        ctx.state.ctx_menu_session_id = session;
        ctx.state.ctx_menu_target_path = ctx.state.current_tab().pane(pane).primary_selected.clone();
        ctx.state.ctx_menu_primary_is_dir = primary_dir;
        reset_overlay(ctx);
        ctx.menu_aim.reset();
        ctx.state.active_popup = ActivePopup::ContextMenu { x, y, pane, submenu: None };
        ctx.state.closing_ctx_menu = false;
        ctx.state.clear_menu_extensions();
        ctx.state.ctx_menu_anim.open_from(0.0, 0.0);
        if let Some(ms) = motion_timer_ms(ctx.state.motion_level) {
            ctx.state.ctx_menu_anim.step(ms as f32 / 1000.);
        }
        ctx.last_anim_tick = Some(Instant::now());
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        let extended_verbs = crate::shell_ext::extended_verbs(modifiers);
        // 先冻结目标，再判断是否请求扩展；超过扩展上限或虚拟目录时仍保留完整快照。
        ctx.state.capture_menu_target(pane, primary_dir, modifiers);
        tracing::debug!(target: "luma_files::menu", session, modifiers, classic = classic_menu, x, y, "files menu open");
        let Some((paths, dirs)) = ctx.state.menu_selection(Some(primary_dir)) else {
            let selected = ctx.state.current_tab().pane(pane).selected_paths.len();
            tracing::debug!(target: "luma_files::menu", session, selected, "files menu core only");
            return;
        };
        let epoch = crate::shell_ext::current_live_ctx_epoch();
        let scope = crate::shell_ext::menu_scope(&paths, &dirs);
        let (cached, exact) = crate::shell_ext::menu_snapshot(&paths, &dirs, true, extended_verbs);
        let items = cached.unwrap_or_else(|| {
            if paths.len() != 1 { return vec![]; }
            let cat = &ctx.state.shell_ext_catalog;
            match scope {
                "drive" => vec![],
                "dir" => cat.directory.clone(),
                _ => cat.file.clone(),
            }
        });
        let count = ctx.state.begin_menu_extensions(scope, items);
        tracing::debug!(exact, count, elapsed_us = started.elapsed().as_micros() as u64, "files menu initial");
        if !exact {
            let delay_ms = std::env::var("LUMA_MENU_TEST_DELAY_MS").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            if delay_ms > 0 {
                let hwnd_raw = ctx.hwnd.0 as isize;
                let (paths, dirs) = (paths.clone(), dirs.clone());
                let _ = std::thread::Builder::new().name("luma-menu-slow-test".into()).spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    crate::shell_ext::request_menu(paths, dirs, hwnd_raw, WM_MENU_READY, session, extended_verbs);
                });
            } else {
                crate::shell_ext::request_menu(paths.clone(), dirs.clone(), ctx.hwnd.0 as isize, WM_MENU_READY, session, extended_verbs);
            }
        }
        let tab = ctx.state.current_tab();
        ctx.pending_menu = Some(PendingMenu {
            session, epoch, tab: tab.id, pane, paths, dirs, started,
            request: tab.pane(pane).active_request_id, awaiting: !exact,
            extended_verbs,
        });
    }

    fn open_context_menu_from_keyboard(ctx: &mut AppContext) {
        let pane = ctx.state.current_tab().active_pane;
        let (primary, selected_info, current_path) = {
            let p = ctx.state.current_tab().pane(pane);
            let info = p.primary_selected.as_ref().and_then(|target_path| {
                p.entries.iter().position(|r| r.full_path.to_string_lossy() == target_path.as_str())
                    .map(|idx| (idx, p.entries[idx].is_dir))
            });
            (p.primary_selected.clone(), info, p.current_path.clone())
        };
        if let Some((idx, is_dir)) = selected_info {
            let anchor = ctx.renderer.rect_for_file_row(pane, idx);
            let (x, y) = anchor
                .map(|r| (r.0.round() as i32, (r.1 + 12.0).round() as i32))
                .unwrap_or((180, 200));
            open_file_menu(ctx, pane, x, y, is_dir, if is_shift_down() { 1 } else { 0 });
        } else if primary.is_some() {
            open_file_menu(ctx, pane, 180, 200, false, if is_shift_down() { 1 } else { 0 });
        } else {
            let y = if current_path.eq_ignore_ascii_case("shell:ThisPc") { 180 } else { 200 };
            open_background_menu(ctx, pane, 180, y);
        }
    }

    fn open_background_menu(ctx: &mut AppContext, pane: PaneId, x: i32, y: i32) {
        prepare_background_menu(ctx, pane, x, y);
        // 命中缓存且系统关闭动画时，没有后续回调可代绘首帧。
        sync_floating_ctx_menu(ctx);
    }

    fn prepare_background_menu(ctx: &mut AppContext, pane: PaneId, x: i32, y: i32) {
        // 测试环境同样可清空缓存，让背景菜单的冷/热对比成立。
        if std::env::var("LUMA_MENU_BENCH_COLD").ok().as_deref() == Some("1") {
            crate::shell_ext::invalidate_live_context_menu_cache();
        }
        ctx.state.system_clipboard_has_files = system_clipboard_has_files(ctx.hwnd);
        ctx.state.activate_pane(pane);
        ctx.state.current_tab_mut().pane_mut(pane).clear_selection();
        trigger_preview_for_primary(ctx);
        cancel_menu_request(ctx);
        reset_overlay(ctx);
        let session = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
        ctx.state.ctx_menu_session_id = session;
        ctx.state.begin_background_menu(pane);
        let shift = unsafe {
            (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(
                windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32,
            ) as u16 & 0x8000) != 0
        } as u8;
        ctx.state.capture_menu_target(pane, false, shift);
        ctx.state.active_popup = ActivePopup::BlankContextMenu { x, y, pane, submenu: None };
        ctx.state.closing_ctx_menu = false;
        ctx.menu_opened_at = Some(Instant::now());
        ctx.menu_first_frame_logged = false;
        ctx.menu_core_logged = false;
        ctx.menu_ext_logged = false;
        ctx.menu_first_rows = 0;
        ctx.menu_source = "background";
        ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
        if let Some(ms) = motion_timer_ms(ctx.state.motion_level) {
            ctx.state.ctx_menu_anim.step(ms as f32 / 1000.);
        }
        ctx.last_anim_tick = Some(Instant::now());
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn change_submenu(ctx: &mut AppContext, next: Option<MenuChild>) -> bool {
        if !ctx.state.request_submenu(next) { return false; }
        ctx.renderer.discard_submenu_hits();
        ctx.floating_ctx_armed = None;
        ctx.floating_ctx_pressed = None;
        if ctx.state.submenu_anim.opening && ctx.state.submenu_anim.progress.value < 0.001 {
            ctx.floating_child_scroll = 0.;
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        true
    }

    fn reset_overlay(ctx: &mut AppContext) {
        ctx.menu_aim.reset();
        ctx.submenu_esc_suppress = None;
        ctx.space_down_at = None;
        ctx.space_hold_triggered = false;
        ctx.state.ctx_menu_locked_win_pos = None;
        ctx.state.ctx_menu_screen_pos = None;
        if ctx.floating_origin.is_some() { watch_menu_press(None); }
        ctx.floating_canvas = None;
        ctx.floating_origin = None;
        ctx.menu_focus = None;
        ctx.menu_navigation.clear();
        ctx.floating_ctx_hits.clear();
        ctx.state.ctx_menu_scroll_y = 0.;
        ctx.floating_child_scroll = 0.;
        ctx.floating_ctx_hover = (-1., -1.);
        reset_menu_pointer(ctx);
        ctx.menu_last_present = None;
        ctx.menu_pointer_dirty = false;
        ctx.floating_menu_bars = Default::default();
        ctx.state.reset_submenu();
    }

    // 桌面和不激活窗口不会发来失焦消息。仅在浮层存续期间接收鼠标按下，不抢捕获。
    fn watch_menu_press(target: Option<HWND>) {
        use windows::Win32::UI::Input::*;
        let mouse = RAWINPUTDEVICE {
            usUsagePage: 1, usUsage: 2,
            dwFlags: if target.is_some() { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: target.unwrap_or_default(),
        };
        if let Err(err) = unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) } {
            tracing::debug!(target:"luma_files::menu", ?err, "外部按下监听切换失败");
        }
    }

    fn menu_pointer_down(lparam: LPARAM) -> bool {
        use windows::Win32::UI::Input::*;
        let mut raw = RAWINPUT::default();
        let mut len = size_of::<RAWINPUT>() as u32;
        unsafe {
            let n = GetRawInputData(HRAWINPUT(lparam.0 as _), RID_INPUT,
                Some(std::ptr::from_mut(&mut raw).cast()), &mut len, size_of::<RAWINPUTHEADER>() as u32);
            n == size_of::<RAWINPUT>() as u32 && raw.header.dwType == RIM_TYPEMOUSE.0
                && raw.data.mouse.Anonymous.Anonymous.usButtonFlags & 0x155 != 0
        }
    }

    fn sync_floating_ctx_menu(ctx: &mut AppContext) {
        if ctx.ctx_menu_hwnd.0.is_null() { return; }
        let Some((x, y)) = ctx.state.floating_anchor() else {
            if ctx.floating_origin.is_some() {
                reset_overlay(ctx);
                unsafe { let _ = ShowWindow(ctx.ctx_menu_hwnd, SW_HIDE); }
            }
            return;
        };
        if ctx.state.closing_ctx_menu {
            reset_menu_pointer(ctx);
            ctx.floating_ctx_hits.clear();
        }
        let (sx, sy) = match ctx.state.ctx_menu_screen_pos {
            Some(pos) => pos,
            None => {
                let mut pt = POINT { x, y };
                if !unsafe { ClientToScreen(ctx.hwnd, &mut pt) }.as_bool() { return; }
                let _ = unsafe { LogicalToPhysicalPointForPerMonitorDPI(Some(ctx.hwnd), &mut pt) };
                ctx.state.ctx_menu_screen_pos = Some((pt.x, pt.y));
                (pt.x, pt.y)
            }
        };
        let _menu_dpi = MenuDpi::enter();
        let (work, dpi) = monitor_work_and_dpi_at(POINT { x: sx, y: sy });
        let session = ctx.state.ctx_menu_session_id;
        let previous = ctx.state.ctx_menu_locked_win_pos.filter(|(sid, ..)| *sid == session)
            .map(|(_, x, y, _)| (x, y));
        let motion = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
        let (menu, actions, children) = FilesRenderer::floating_model(&ctx.state);
        let mut screen = menu.on_screen([work.left, work.top, work.right, work.bottom], dpi,
            (sx, sy), previous, ctx.state.ctx_menu_scroll_y, ctx.floating_child_scroll,
            &ctx.state.ctx_menu_anim, &ctx.state.submenu_anim, motion);
        ctx.menu_pointer_dirty = false;
        if let Some(last) = ctx.menu_last_present.replace(Instant::now()) {
            ctx.floating_menu_bars.tick(last.elapsed().as_secs_f32());
        }
        ctx.floating_menu_bars.animate_layout(&mut screen.layout,session,motion);
        let layout = &screen.layout;
        let origin = (screen.x, screen.y);
        if ctx.floating_origin != Some(origin) || ctx.floating_ctx_dpi != dpi {
            tracing::debug!(target: "luma_files::menu", dpi, x=screen.x, y=screen.y,
                w=screen.width, h=screen.height, root_scroll=layout.max_scroll,
                child_scroll=layout.child_max_scroll, "浮层菜单布局");
            if let Some((old_x, old_y)) = ctx.floating_origin {
                let old_scale = ctx.floating_ctx_dpi.max(96) as f32 / 96.;
                let new_scale = dpi.max(96) as f32 / 96.;
                let local = |(x, y): (f32, f32)| (
                    ((old_x - screen.x) as f32 + x * old_scale) / new_scale,
                    ((old_y - screen.y) as f32 + y * old_scale) / new_scale,
                );
                if ctx.floating_ctx_hover != (-1., -1.) {
                    ctx.floating_ctx_hover = local(ctx.floating_ctx_hover);
                }
                ctx.floating_ctx_pressed = ctx.floating_ctx_pressed.map(local);
            }
        }
        if ctx.floating_origin.is_none() { watch_menu_press(Some(ctx.ctx_menu_hwnd)); }
        ctx.floating_origin = Some(origin);
        ctx.menu_navigation.clear();
        ctx.menu_navigation.extend(layout.keyboard_rows());
        if let Some((slot, target)) = &ctx.menu_focus {
            ctx.floating_ctx_hover = layout.hits()
                .find(|(id, _)| id == slot && &FilesRenderer::menu_target(*id, &actions, &children) == target)
                .map(|(_, r)| (r.x + r.w / 2., r.y + r.h / 2.)).unwrap_or((-1., -1.));
        }
        ctx.floating_menu_bars.sync(layout);
        ctx.floating_menu_bars.track_rows(layout,ctx.floating_ctx_hover,motion);
        if ctx.floating_menu_bars.is_animating(){kick_motion_timer(ctx.hwnd,ctx.state.motion_level);}
        ctx.floating_ctx_dpi = dpi;
        let d2d = ctx.renderer.d2d_factory().clone();
        let hits = present_layered_d2d_overlay(
            &mut ctx.floating_canvas, ctx.ctx_menu_hwnd, &d2d, screen.x, screen.y, screen.width, screen.height, dpi,
            |rt| ctx.renderer.render_floating_ctx_on_dc(rt, &ctx.state, &menu, layout, &actions, &children,
                ctx.floating_ctx_hover, ctx.floating_ctx_pressed, &ctx.floating_menu_bars),
        );
        let rows_now = menu.rows.len();
        let children_now = menu.children.len();
        let (target_count, target_scope) = match ctx.state.ctx_menu_target.as_ref().filter(|t| !t.items.is_empty()) {
            Some(t) => (t.items.len(), t.scope),
            None => {
                let p = ctx.state.current_tab().active();
                (p.selected_paths.len().max(p.primary_selected.is_some() as usize), "none")
            }
        };
        if !ctx.state.closing_ctx_menu {
            if !ctx.menu_first_frame_logged && let Some(opened) = ctx.menu_opened_at {
                ctx.menu_first_frame_logged = true;
                ctx.menu_first_rows = rows_now;
                tracing::debug!(target: "luma_files::menu", session, source = ctx.menu_source,
                    first_frame_us = opened.elapsed().as_micros() as u64,
                    rows = rows_now, children = children_now,
                    hits = hits.as_ref().map_or(0, |h| h.len()),
                    targets = target_count, scope = target_scope, "menu first frame");
            }
            ctx.state.ctx_menu_locked_win_pos = Some((session, screen.root.0, screen.root.1, screen.left));
            if hits.is_some() && std::env::var_os("LUMA_MENU_DIAG").is_some() {
                for child in [false,true] {
                    if let Some((y,goal,opacity)) = ctx.floating_menu_bars.highlight_sample(child) {
                        tracing::debug!(target:"luma_files::menu",session,child,y,goal,opacity,"menu glide");
                    }
                }
            }
            ctx.floating_ctx_hits = hits.unwrap_or_default();
            if std::env::var_os("LUMA_MENU_DIAG").is_some() {
                let scale = ctx.floating_ctx_dpi.max(96) as f32 / 96.0;
                let mut parts = Vec::new();
                for hit in &ctx.floating_ctx_hits {
                    let tag = match &hit.target {
                        HitTarget::CtxAction(action) => format!("a={action}"),
                        HitTarget::CtxRunShellExt(cmd) => ctx.state.active_ext_verbs.iter()
                            .position(|entry| &entry.command == cmd)
                            .map(|index| format!("x={index}"))
                            .unwrap_or_else(|| "x=?".to_string()),
                        HitTarget::CtxSetTag(_) => "tag".to_string(),
                        _ => "o".to_string(),
                    };
                    parts.push(format!(
                        "{tag}@{:.0},{:.0},{:.0},{:.0}",
                        screen.x as f32 + hit.rect.left * scale,
                        screen.y as f32 + hit.rect.top * scale,
                        screen.x as f32 + hit.rect.right * scale,
                        screen.y as f32 + hit.rect.bottom * scale,
                    ));
                }
                tracing::info!(target: "luma_files::menu", session, "menu hits {}", parts.join(" "));
            }
            if !ctx.menu_core_logged && let Some(opened) = ctx.menu_opened_at {
                ctx.menu_core_logged = true;
                tracing::debug!(target: "luma_files::menu", session, source = ctx.menu_source,
                    core_us = opened.elapsed().as_micros() as u64,
                    hits = ctx.floating_ctx_hits.len(), rows = rows_now,
                    targets = target_count, scope = target_scope, "menu core ready");
            }
            if ctx.menu_first_frame_logged && !ctx.menu_ext_logged && rows_now > ctx.menu_first_rows
                && let Some(opened) = ctx.menu_opened_at {
                ctx.menu_ext_logged = true;
                tracing::debug!(target: "luma_files::menu", session, source = ctx.menu_source,
                    ext_us = opened.elapsed().as_micros() as u64,
                    rows = rows_now, added_rows = rows_now - ctx.menu_first_rows,
                    targets = target_count, scope = target_scope, "menu ext shown");
            }
            ctx.floating_ctx_max_scroll = layout.max_scroll;
            ctx.state.ctx_menu_scroll_y = ctx.state.ctx_menu_scroll_y.clamp(0., layout.max_scroll);
            ctx.floating_main_bounds = layout.main_bounds;
            ctx.floating_child_bounds = layout.child_bounds;
            ctx.floating_child_max_scroll = layout.child_max_scroll;
            ctx.floating_child_scroll = ctx.floating_child_scroll.clamp(0., layout.child_max_scroll);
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
            let mut got_pt = unsafe { GetCursorPos(&mut pt) }.is_ok();
            let mut kill_timer = false;
            DRAG_CAPSULE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() && let Some(dc) = guard.as_mut() {
                    if !dc.visible {
                        kill_timer = true;
                        return;
                    }
                    if let Some((start,anchor,_))=dc.exit {
                        if start.elapsed().as_millis() >= 125 {
                            kill_timer=true;
                            dc.visible=false;
                            dc.canvas=None;
                            dc.exit=None;
                            dc.last_cursor_x=None;
                            dc.pendulum=Default::default();
                            unsafe { let _=ShowWindow(dc.hwnd,SW_HIDE); }
                            return;
                        }
                        pt=anchor;
                        got_pt=true;
                    }
                    let now_p = Instant::now();
                    let dt_p = now_p.duration_since(dc.last_tick).as_secs_f32().clamp(0.004, 0.05);
                    dc.last_tick = now_p;
                    let (work, dpi) = if got_pt { monitor_work_and_dpi_at(pt) } else { (RECT::default(), 96) };
                    let dpi_scale = (dpi.max(96) as f32) / 96.0;
                    if got_pt {
                        if let Some(prev_x) = dc.last_cursor_x.replace(pt.x)
                            && pt.x != prev_x
                        {
                            let vx_dip = ((pt.x - prev_x) as f32 / dpi_scale) / dt_p;
                            dc.pendulum.apply_velocity(vx_dip);
                        }
                    }
                    let still_swinging = dc.pendulum.step(dt_p);
                    if !still_swinging && dc.exit.is_none() {
                        kill_timer = true;
                    }
                    if got_pt {
                        present_drag_capsule(dc, pt, work, dpi);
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

    fn reset_menu_pointer(ctx: &mut AppContext) {
        ctx.floating_ctx_pressed = None;
        ctx.floating_ctx_armed = None;
        ctx.floating_menu_bars.release();
        ctx.floating_menu_bars.leave();
        if !ctx.ctx_menu_hwnd.0.is_null() && unsafe { GetCapture() } == ctx.ctx_menu_hwnd {
            unsafe { let _ = ReleaseCapture(); }
        }
    }

    fn set_menu_scroll(ctx: &mut AppContext, child: bool, offset: f32) {
        if child {
            ctx.floating_child_scroll = offset.clamp(0., ctx.floating_child_max_scroll);
        } else {
            ctx.state.ctx_menu_scroll_y = offset.clamp(0., ctx.floating_ctx_max_scroll);
        }
    }

    fn menu_client_point(ctx: &AppContext, pt: POINT) -> Option<(f32, f32)> {
        let (x, y) = ctx.floating_origin?;
        let scale = ctx.floating_ctx_dpi.max(96) as f32 / 96.;
        Some(((pt.x - x) as f32 / scale, (pt.y - y) as f32 / scale))
    }

    fn menu_wheel(ctx: &mut AppContext, point: POINT, delta: f32) {
        ctx.menu_aim.reset();
        if ctx.state.closing_ctx_menu || ctx.floating_menu_bars.dragging() { return; }
        let Some((x, y)) = menu_client_point(ctx, point) else { return };
        if !ctx.floating_menu_bars.within_layer_or_gap(x, y) { return; }
        let child = ctx.floating_child_bounds.w > 0. && ctx.floating_child_bounds.contains(x, y);
        if child && !ctx.state.submenu_anim.opening { return; }
        let old = if child { ctx.floating_child_scroll } else { ctx.state.ctx_menu_scroll_y };
        let step = -(delta / 120.) * 2. * luma_ui::menu::LumaMenuVisualTokens::dark_default().item_height;
        ctx.menu_focus = None;
        set_menu_scroll(ctx, child, old + step);
        ctx.floating_ctx_armed = None;
        ctx.floating_ctx_pressed = None;
        ctx.floating_ctx_hover = (x, y);
        sync_floating_ctx_menu(ctx);
    }

    fn leave_menu_layers(ctx: &mut AppContext, point: POINT) {
        if ctx.menu_focus.is_none() && !ctx.floating_menu_bars.dragging() && ctx.floating_ctx_armed.is_none()
            && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { submenu: Some(_), .. }
                | ActivePopup::BlankContextMenu { submenu: Some(_), .. })
            && let Some((x, y)) = menu_client_point(ctx, point)
            && !ctx.floating_menu_bars.within_layer_or_gap(x, y)
            && change_submenu(ctx, None)
        {
            sync_floating_ctx_menu(ctx);
        }
    }

    fn menu_child(state: &LumaFilesState, target: &HitTarget) -> Option<MenuChild> {
        match (&state.active_popup, target) {
            (ActivePopup::ContextMenu { .. }, HitTarget::CtxAction(action)) =>
                FileCtxSubmenu::hover(action).map(MenuChild::File),
            (ActivePopup::ContextMenu { .. }, HitTarget::CtxRunShellExt(cmd)) =>
                state.active_ext_verbs.iter().position(|e| &e.command == cmd && !e.sub_items.is_empty())
                    .map(|i| MenuChild::File(FileCtxSubmenu::ExtSub(i))),
            (ActivePopup::BlankContextMenu { .. }, HitTarget::BlankGroup(i)) =>
                Some(MenuChild::Blank(BlankSubmenu::Extension(*i))),
            (ActivePopup::BlankContextMenu { .. }, HitTarget::BlankAction(action)) =>
                BlankSubmenu::parent(action).map(MenuChild::Blank),
            _ => None,
        }
    }

    fn floating_key(ctx: &mut AppContext, vk: u16, shift: bool, repeat: bool) {
        ctx.menu_aim.reset();
        if ctx.state.closing_ctx_menu { return; }
        // 子菜单是否存在与开合动画进度无关，动画结束后 Esc 仍应只退一层。
        let child = ctx.state.current_submenu().is_some();
        if vk == VK_ESCAPE.0 || vk == VK_LEFT.0 {
            if child {
                change_submenu(ctx, None);
                // 以屏幕坐标记录，子菜单收起后窗口原点变化不影响判断。
                let mut point = POINT::default();
                ctx.submenu_esc_suppress = unsafe { GetCursorPos(&mut point) }
                    .is_ok()
                    .then_some((point.x, point.y));
                let (menu, actions, _) = FilesRenderer::floating_model(&ctx.state);
                ctx.menu_focus = menu.rows.iter().position(|row| row.active)
                    .map(|i| (FileSlot::Row(i), actions[i].clone()));
            } else if vk == VK_ESCAPE.0 {
                close_popup_animated(ctx);
            }
            return;
        }
        let over = ctx.floating_ctx_hover;
        let pointed = ctx.floating_ctx_hits.iter().rev().find(|h|
            over.0 >= h.rect.left && over.0 <= h.rect.right && over.1 >= h.rect.top && over.1 <= h.rect.bottom);
        if vk == VK_RETURN.0 || vk == VK_SPACE.0 || vk == VK_RIGHT.0 {
            if repeat { return; }
            if let Some(hit) = pointed && ctx.menu_focus.as_ref().is_none_or(|(_, t)| t == &hit.target) {
                let target = hit.target.clone();
                if let Some(next) = menu_child(&ctx.state, &target) {
                    change_submenu(ctx, Some(next));
                    let (_, _, children) = FilesRenderer::floating_model(&ctx.state);
                    ctx.menu_focus = children.first().cloned().map(|t| (FileSlot::Child(0), t));
                    ctx.floating_child_scroll = 0.;
                } else if vk != VK_RIGHT.0 {
                    dispatch_hit_target(ctx, target, 0., 0.);
                }
            }
            return;
        }
        let backwards = vk == VK_UP.0 || (vk == 9 && shift);
        if !backwards && vk != VK_DOWN.0 && vk != 9 && vk != VK_HOME.0 && vk != VK_END.0 { return; }
        let rows: Vec<_> = ctx.menu_navigation.iter().copied()
            .filter(|(slot, _)| matches!(slot, FileSlot::Child(_)) == child).collect();
        let len = rows.len();
        if len == 0 { return; }
        let current = ctx.menu_focus.as_ref().and_then(|(slot, _)| rows.iter().position(|(s, _)| s == slot));
        let index = if vk == VK_HOME.0 { 0 }
            else if vk == VK_END.0 { len - 1 }
            else if backwards { (current.unwrap_or(0) + len - 1) % len }
            else { current.map_or(0, |i| (i + 1) % len) };
        let (slot, offset) = rows[index];
        let (_, actions, children) = FilesRenderer::floating_model(&ctx.state);
        if matches!(slot, FileSlot::Row(i) if i >= actions.len())
            || matches!(slot, FileSlot::Child(i) if i >= children.len()) {
            ctx.menu_focus = None;
            return;
        }
        ctx.menu_focus = Some((slot, FilesRenderer::menu_target(slot, &actions, &children)));
        set_menu_scroll(ctx, child, offset);
    }

    unsafe extern "system" fn floating_ctx_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_INPUT {
            if menu_pointer_down(lparam) {
                let pos = unsafe { windows::Win32::UI::WindowsAndMessaging::GetMessagePos() };
                let pt = POINT { x: pos as i16 as i32, y: (pos >> 16) as i16 as i32 };
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(ctx) = guard.as_mut()
                        && let Some((x,y)) = menu_client_point(ctx, pt)
                        && !ctx.floating_main_bounds.contains(x,y) && !ctx.floating_child_bounds.contains(x,y)
                    {
                        dismiss_menu_on_outside_press(ctx);
                        repaint(ctx.hwnd);
                    }
                });
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        use luma_ui::touch::{self, Mode};
        let mode = touch::target_point(hwnd, msg, wparam).and_then(|((x, y), scale)| {
            APP.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let ctx = guard.as_ref()?;
                let (x, y) = (x as f32 / scale, y as f32 / scale);
                if ctx.floating_menu_bars.hit(x, y).is_some() { return Some(Mode::Drag); }
                let hit = ctx.floating_ctx_hits.iter().rev().find(|h|
                    x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom);
                Some(Mode::Target(touch::target_key(format!("{:?}", hit.map(|h| &h.target)))))
            })
        }).unwrap_or(Mode::Scroll);
        if let Some(result) = touch::handle(hwnd, msg, wparam, lparam, mode) { return result; }
        match msg {
            windows::Win32::UI::WindowsAndMessaging::WM_MOUSEACTIVATE => {
                tracing::trace!(target: "luma_files::menu", "浮层保留主窗口焦点");
                LRESULT(windows::Win32::UI::WindowsAndMessaging::MA_NOACTIVATE as isize)
            }
            WM_MOUSELEAVE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        ctx.menu_aim.reset();
                        ctx.tracking_menu_pointer = false;
                        ctx.floating_menu_bars.leave();
                        if ctx.floating_menu_bars.is_animating() { kick_motion_timer(ctx.hwnd, ctx.state.motion_level); }
                        let mut point = POINT::default();
                        if unsafe { GetCursorPos(&mut point) }.is_ok() { leave_menu_layers(ctx, point); }
                        ctx.floating_ctx_hover = (-1., -1.);
                        if ctx.state.floating_anchor().is_some() && !ctx.state.closing_ctx_menu {
                            if ctx.state.set_active_hover_key(None) {
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            }
                            sync_floating_ctx_menu(ctx);
                        }
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE | WM_TIMER if msg == WM_MOUSEMOVE || wparam.0 == TIMER_MENU_AIM => {
                if msg == WM_TIMER { unsafe { let _ = KillTimer(Some(hwnd),TIMER_MENU_AIM); } }
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let (fx,fy) = if msg == WM_TIMER {
                            if !ctx.menu_aim.pending() { return; }
                            let mut point = POINT::default();
                            if unsafe { GetCursorPos(&mut point) }.is_err() { return; }
                            let Some(pt) = menu_client_point(ctx,point) else {return};
                            pt
                        } else { (x_px / scale, y_px / scale) };
                        if let Some((sx, sy)) = ctx.submenu_esc_suppress {
                            // 只比较真实指针位置；窗口自身缩放引发的移动消息不算用户移动。
                            let mut cursor = POINT::default();
                            if unsafe { GetCursorPos(&mut cursor) }.is_ok()
                                && (cursor.x - sx).abs() <= 2 && (cursor.y - sy).abs() <= 2
                            {
                                return;
                            }
                            ctx.submenu_esc_suppress = None;
                        }
                        if !ctx.tracking_menu_pointer {
                            ctx.tracking_menu_pointer = track_pointer_leave(hwnd);
                        }
                        ctx.menu_focus = None;
                        if !ctx.state.closing_ctx_menu
                            && ctx.state.floating_anchor().is_some()
                        {
                            let scroll = ctx.floating_menu_bars.pointer(fx, fy);
                            if ctx.floating_menu_bars.is_animating() { kick_motion_timer(ctx.hwnd, ctx.state.motion_level); }
                            if let Some((child, offset)) = scroll { set_menu_scroll(ctx, child, offset); }
                            if scroll.is_some() || ctx.floating_menu_bars.dragging() || ctx.floating_menu_bars.hot() {
                                if scroll.is_some() || ctx.floating_menu_bars.dragging() {
                                    ctx.menu_aim.reset();
                                }
                                ctx.floating_ctx_hover = (fx,fy);
                                ctx.state.set_active_hover_key(None);
                                sync_floating_ctx_menu(ctx);
                                return;
                            }
                            let hit_rec = ctx
                                .floating_ctx_hits
                                .iter()
                                .rev()
                                .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom);
                            let inside_child = ctx.floating_child_bounds.contains(fx,fy);
                            let hit_t = hit_rec.map(|h| h.target.clone());
                            let next = hit_t.as_ref().and_then(|t| menu_child(&ctx.state,t));
                            let (ox,oy) = ctx.floating_origin.unwrap_or_default();
                            let point = (ox as f32 + (fx*scale).round(), oy as f32 + (fy*scale).round());
                            let child = ctx.floating_child_bounds;
                            if !inside_child && ctx.state.submenu_anim.opening && child.w>0.
                                && ctx.state.current_submenu() != next
                                && let Some(ms) = ctx.menu_aim.delay(point,
                                    luma_ui::RectF::new(ox as f32+child.x*scale,oy as f32+child.y*scale,
                                        child.w*scale,child.h*scale), Instant::now())
                                && unsafe { SetTimer(Some(hwnd),TIMER_MENU_AIM,ms,None) } != 0
                            {
                                tracing::trace!(target:"luma_files::menu",ms,"等待子菜单方向");
                                return;
                            }
                            ctx.menu_aim.track(point);
                            ctx.floating_ctx_hover = (fx,fy);
                            let fkey = hit_rec.map(|h| {
                                FilesRenderer::rect_hover_key(h.rect.left, h.rect.top, h.rect.right, h.rect.bottom)
                            });
                            if ctx.state.set_active_hover_key(fkey) {
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            }
                            if !inside_child && hit_t.is_some() {
                                change_submenu(ctx, next);
                            }
                            // 输入持续到达时也推进动画，末次移动由定时器补画。
                            if motion_timer_ms(ctx.state.motion_level).is_some()
                                && ctx.menu_last_present.is_some_and(|t| t.elapsed().as_millis() < 8)
                            {
                                ctx.menu_pointer_dirty = true;
                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            } else {
                                sync_floating_ctx_menu(ctx);
                            }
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let fx = x_px / scale;
                        let fy = y_px / scale;
                        if ctx.state.closing_ctx_menu { return; }
                        ctx.menu_focus = None;
                        ctx.floating_ctx_hover = (fx, fy);
                        ctx.menu_aim.reset();
                        if let Some((child, offset)) = ctx.floating_menu_bars.press(fx, fy) {
                            ctx.floating_ctx_armed = None;
                            ctx.floating_ctx_pressed = None;
                            ctx.state.set_active_hover_key(None);
                            arm_capture = true;
                            set_menu_scroll(ctx, child, offset);
                            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            sync_floating_ctx_menu(ctx);
                            return;
                        }
                        let hit_t = ctx
                            .floating_ctx_hits
                            .iter()
                            .rev()
                            .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom)
                            .map(|h| h.target.clone());
                        if let Some(target) = hit_t {
                            if let Some((x, y)) = ctx.floating_origin {
                                ctx.menu_aim.track((x as f32 + x_px, y as f32 + y_px));
                            }
                            if let HitTarget::CtxRunShellExt(ref cmd) = target
                                && let Some(idx) = ctx.state.active_ext_verbs.iter().position(|e| &e.command == cmd && !e.sub_items.is_empty())
                                && !ctx.floating_child_bounds.contains(fx, fy)
                                && matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. })
                            {
                                change_submenu(ctx, Some(MenuChild::File(FileCtxSubmenu::ExtSub(idx))));
                                sync_floating_ctx_menu(ctx);
                                return;
                            }
                            ctx.floating_ctx_pressed = Some((fx, fy));
                            ctx.floating_ctx_armed = Some(target);
                            arm_capture = true;
                            sync_floating_ctx_menu(ctx);
                        } else if !ctx.floating_main_bounds.contains(fx, fy) && !ctx.floating_child_bounds.contains(fx, fy) {
                            dismiss_menu_on_outside_press(ctx);
                        } else {
                            ctx.floating_ctx_pressed = None;
                            ctx.floating_ctx_armed = None;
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
                let mut main_hwnd = HWND::default();
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        main_hwnd = ctx.hwnd;
                        let scale = (ctx.floating_ctx_dpi.max(96) as f32) / 96.0;
                        let (fx, fy) = (x_px / scale, y_px / scale);
                        ctx.floating_ctx_hover = (fx, fy);
                        ctx.floating_ctx_pressed = None;
                        let armed = ctx.floating_ctx_armed.take();
                        let dragging = ctx.floating_menu_bars.dragging();
                        if let Some((child, offset)) = ctx.floating_menu_bars.pointer(fx, fy) {
                            set_menu_scroll(ctx, child, offset);
                        }
                        ctx.floating_menu_bars.release();
                        if ctx.floating_menu_bars.is_animating() { kick_motion_timer(ctx.hwnd, ctx.state.motion_level); }
                        // 先取出按下目标，再释放捕获以免同步失捕消息清空目标。
                        if unsafe { GetCapture() } == hwnd { unsafe { let _ = ReleaseCapture(); } }
                        if !dragging && !ctx.state.closing_ctx_menu && !ctx.floating_menu_bars.hot()
                            && let Some(armed) = armed
                            && let Some(rel) = ctx.floating_ctx_hits.iter().rev()
                                .find(|h| fx >= h.rect.left && fx <= h.rect.right && fy >= h.rect.top && fy <= h.rect.bottom)
                            && rel.target == armed
                        {
                            tracing::trace!(target: "luma_files::menu", "松开执行菜单项");
                            dispatch_hit_target(ctx, armed, 0.0, 0.0);
                        }
                    }
                });
                if !main_hwnd.0.is_null() { repaint(main_hwnd); }
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        reset_menu_pointer(ctx);
                        if msg == WM_CANCELMODE { dismiss_menu_on_outside_press(ctx); }
                        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                        sync_floating_ctx_menu(ctx);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let point = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        menu_wheel(ctx, point, delta);
                    }
                });
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if (wparam.0 as u16) == VK_ESCAPE.0 {
                    let mut main_hwnd = HWND::default();
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            main_hwnd = ctx.hwnd;
                            close_popup_animated(ctx);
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
                && (ctx.state.floating_anchor().is_some()
                    || ctx.state.closing_ctx_menu
                    || (!ctx.ctx_menu_hwnd.0.is_null() && unsafe { IsWindowVisible(ctx.ctx_menu_hwnd).as_bool() }))
            {
                sync_floating_ctx_menu(ctx);
            }
        });
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn open_summary(ctx: &mut AppContext, paths: Vec<PathBuf>) {
        let summary = crate::property_summary::PropertySummary::loading(paths);
        tracing::trace!(target: "luma_files::menu", count = summary.paths.len(), "打开属性摘要");
        ctx.engine.send(WorkerCmd::LoadPropertySummary { summary: summary.clone() });
        ctx.state.properties_modal = None;
        ctx.state.property_summary = Some(summary);
        ctx.state.open_popup(ActivePopup::PropertiesModal);
        sync_floating_ctx_menu(ctx);
    }

    fn activate_row(ctx:&mut AppContext,pane:PaneId,idx:usize){
                            ctx.state.activate_pane(pane);
                            if let Some(row) = ctx.state.current_tab().pane(pane).entries.get(idx).cloned() {
                                if row.is_dir {
                                    let next = row.full_path.to_string_lossy().into_owned();
                                    ctx.state.current_tab_mut().pane_mut(pane).navigate_to(next.clone());
                                    send_navigate(ctx, pane, next, None);
                                } else if crate::state::is_supported_archive_path(&row.full_path) {
                                    let virt = crate::state::format_archive_virtual_path(
                                        &row.full_path.to_string_lossy(),
                                        "",
                                    );
                                    ctx.state.current_tab_mut().pane_mut(pane).navigate_to(virt.clone());
                                    send_navigate(ctx, pane, virt, None);
                                } else {
                                    ctx.engine.send(WorkerCmd::OpenDefault { path: row.full_path });
                                }
                            }
    }

    fn open_selection_properties(ctx: &mut AppContext) {
        let pane = ctx.state.current_tab().active();
        let paths = ctx.state.selection_for_action(pane);
        match paths.len() {
            0 if !pane.selected_paths.is_empty() => set_toast(ctx, "选中项已不在当前视图中"),
            0 => {
                let current = PathBuf::from(&pane.current_path);
                open_custom_properties(ctx, current);
            }
            1 => open_custom_properties(ctx, paths.into_iter().next().unwrap()),
            _ => open_summary(ctx, paths),
        }
    }

    fn open_custom_properties(ctx: &mut AppContext, path: PathBuf) {
        if crate::state::drive_root(&path).is_some() {
            return open_summary(ctx, vec![path]);
        }
        if detect_folder_template(&path.to_string_lossy(), &[]) == FolderTemplate::Devices {
            let drives = ctx.state.sidebar_drives.iter().filter(|d| d.is_drive)
                .map(|d| PathBuf::from(&d.path)).collect();
            return open_summary(ctx, drives);
        }
        ctx.state.property_summary = None;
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
            "正在统计…".to_string()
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
            "正在统计…".to_string()
        } else {
            format!("{} ({} 字节)", format_bytes_adaptive(on_disk), on_disk)
        };
        let scan_token = is_dir.then(|| std::sync::Arc::new(()));
        if let Some(token) = &scan_token {
            ctx.engine.send(WorkerCmd::ScanProperties { path: path.clone(), token: std::sync::Arc::downgrade(token) });
        }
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
                    return format!("{:04}/{:02}/{:02} {:02}:{:02}", sl.wYear, sl.wMonth, sl.wDay, sl.wHour, sl.wMinute);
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
        let template = ctx.state.folder_templates.get(&normalize_path_key(&path.to_string_lossy())).copied();
        let active = FolderTemplate::CHOICES.iter().position(|t| *t == template).unwrap_or(0);
        ctx.state.share_controls=Default::default();
        ctx.state.properties_modal = Some(PropertiesModalState {
            sharing:Default::default(),
            tab_indicator:luma_ui::SlideIndicator::new(0.,1.),
            template_indicator: luma_ui::SlideIndicator::new(active as f32, 1.),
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
            scan_token,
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
        tracing::trace!(target: "luma_files::menu", is_dir, "打开属性");
        ctx.state.open_popup(ActivePopup::PropertiesModal);
        sync_floating_ctx_menu(ctx);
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
            HitTarget::TagAction(action) => {
                use luma_ui::file_tags::TagAction::*;
                Some(match action {
                    Toggle => "展开或折叠本地标记".to_owned(),
                    Create => "新建 Luma 标记，不写入 System.Keywords".to_owned(),
                    ClearFilter => "取消标记筛选".to_owned(),
                    ClearSelection => "移除所选项目的本地标记".to_owned(),
                    Filter(t) => format!("筛选「{}」，再次点击清除", ctx.state.tag_catalog.label(t)),
                    Assign(t) => format!("将所选项目的标记设为「{}」", ctx.state.tag_catalog.label(t)),
                    Rename(t) => format!("重命名标记「{}」", ctx.state.tag_catalog.label(t)),
                    Delete(t) => format!("删除标记「{}」", ctx.state.tag_catalog.label(t)),
                })
            }
            HitTarget::CopyAddressPath => Some("复制当前目录路径".to_string()),
            HitTarget::StopCloud(_) => Some("取消本批云盘操作，已生效的保留策略不会回滚".into()),
            HitTarget::StopDevice(_) => Some("取消后续项目，已完成的操作会保留".into()),
            HitTarget::CopyStatusPath => {
                let active = ctx.state.current_tab().active();
                Some(active.primary_selected.clone().unwrap_or_else(|| active.current_path.clone()))
            }
            HitTarget::CmdNewFolder => Some("新建文件夹".to_string()),
            HitTarget::CmdCut => Some("剪切 (Ctrl+X)".to_string()),
            HitTarget::AddressHistory => Some("当前窗格的浏览历史".into()),
            HitTarget::CrumbList(_) => Some("切换到同级文件夹".into()),
            HitTarget::CmdCopy => Some("复制 (Ctrl+C)".to_string()),
            HitTarget::CmdPaste => Some("粘贴 (Ctrl+V)".to_string()),
            HitTarget::CmdRename => Some("重命名 (F2)".to_string()),
            HitTarget::CmdZip => Some("压缩为 ZIP".to_string()),
            HitTarget::CmdDelete => {
                if ctx.state.current_tab().active().current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
                    Some("从回收站永久删除 (Delete)".to_string())
                } else {
                    Some("移至回收站 (Delete) · 按住 Shift 永久删除".to_string())
                }
            }
            HitTarget::CmdSelectAll => Some("全选 (Ctrl+A)".to_string()),
            HitTarget::CmdInvertSel => Some("反向选择".to_string()),
            HitTarget::CmdClearSel => Some("取消选择".to_string()),
            HitTarget::BtnSortMenu => Some(format!("按{}{} · 排序与分组",ctx.state.sort_field.label(),if ctx.state.sort_asc {"升序"}else{"降序"})),
            HitTarget::BtnViewMenu => Some("查看样式与显示项".to_string()),
            HitTarget::BtnToggleDual => Some("切换 MT 双栏模式".to_string()),
            HitTarget::BtnToggleDetails => Some("详细信息窗格 (Alt+Shift+P)".into()),
            HitTarget::BtnTogglePreview => Some("切换右侧预览窗格".to_string()),
            HitTarget::MoreAction("undo") => Some(format!("撤销{} (Ctrl+Z)",ctx.state.last_undo_label.as_deref().unwrap_or(""))),
            HitTarget::MoreAction("redo") => Some(format!("重做{} (Ctrl+Y)",ctx.state.last_redo_label.as_deref().unwrap_or(""))),
            HitTarget::MoreAction("map_drive") => Some("映射网络驱动器".into()),
            HitTarget::MoreAction("add_network") => Some("添加网络位置".into()),
            HitTarget::MoreAction("disconnect_drive") => Some("断开网络驱动器".into()),
            HitTarget::MoreAction("luma_settings") => Some("文件夹选项".into()),
            HitTarget::BtnMoreMenu => Some("更多文件操作".into()),
            HitTarget::PaneSwap => Some("交换左右两栏目录".to_string()),
            HitTarget::PaneSync => Some("同步另一栏到当前目录".to_string()),
            HitTarget::PaneSelectDiff(_) => Some("选中与另一栏有差异的项目".to_string()),
            HitTarget::PaneCopyToOther(PaneId::Left) => Some("复制选中项到右栏".to_string()),
            HitTarget::PaneCopyToOther(PaneId::Right) => Some("复制选中项到左栏".to_string()),
            HitTarget::PaneMoveToOther(PaneId::Left) => Some("移动选中项到右栏".to_string()),
            HitTarget::PaneMoveToOther(PaneId::Right) => Some("移动选中项到左栏".to_string()),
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

    fn zip_target(path:&std::path::Path)->Option<(PathBuf,PathBuf)>{
        let (file,inner)=crate::state::parse_archive_virtual_path(&path.to_string_lossy())?;
        let file=PathBuf::from(file);
        (file.is_absolute()&&file.extension().is_some_and(|e|e.eq_ignore_ascii_case("zip"))).then(||(file,PathBuf::from(inner)))
    }

    fn prepare_zip(ctx:&mut AppContext,file:PathBuf,prefix:PathBuf,add:Vec<PathBuf>,remove:Vec<PathBuf>)->bool{
        if ctx.state.conflict_dialog.open||ctx.guarded_action.is_some(){return false}
        let Ok(stamp)=crate::engine_worker::win::capture_delete_identity(&file) else{
            set_toast(ctx,"无法读取压缩包，请检查文件是否存在");return false;
        };
        let (label,message)=if add.is_empty(){
            ("移除",format!("从 ZIP 中移除 {} 个项目及其内容？\n保留原压缩包备份。",remove.len()))
        }else{
            ("更新",format!("将 {} 个项目复制到 ZIP？同名文件将被替换。\n源文件保留，原压缩包会备份。",add.len()))
        };
        let title=file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        ctx.guarded_action=Some(WorkerCmd::UpdateZip{file,stamp,prefix,add,remove});
        ctx.state.clear_input_focus();
        ctx.state.open_popup(ActivePopup::ConflictModal);
        ctx.state.conflict_dialog.open_guarded(title,message,label);
        if motion_timer_ms(ctx.state.motion_level).is_none(){ctx.state.conflict_dialog.anim.snap(1.);}
        kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
        repaint(ctx.hwnd);
        true
    }

    fn dispatch_delete_selected(ctx: &mut AppContext, paths: Vec<PathBuf>, permanent: bool) {
        if paths.is_empty() {
            return;
        }
        if paths.iter().any(|p|crate::state::portable_path(&p.to_string_lossy())){
            if ctx.state.conflict_dialog.open || ctx.guarded_action.is_some() || !paths.iter().all(|p|crate::state::portable_path(&p.to_string_lossy())){return;}
            let message=format!("将从设备永久删除 {} 个项目，文件夹中的内容也会删除，不能通过回收站恢复。",paths.len());
            let Some(task) = ctx.state.device_task.begin(paths.len(), true) else {
                set_toast(ctx, "设备操作尚未结束，可从「更多」查看或取消");
                return;
            };
            ctx.guarded_action=Some(WorkerCmd::Portable{paths,dest:None,owner:ctx.hwnd.0 as isize,task});
            ctx.state.clear_input_focus();
            ctx.state.open_popup(ActivePopup::ConflictModal);
            ctx.state.conflict_dialog.open_guarded("从便携设备删除？",message,"永久删除");
            if motion_timer_ms(ctx.state.motion_level).is_none(){ctx.state.conflict_dialog.anim.snap(1.);}
            kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
            repaint(ctx.hwnd);
            return;
        }
        if paths.iter().any(|p|crate::state::is_archive_virtual_path(&p.to_string_lossy())){
            let Some((file,_))=zip_target(&paths[0]) else{set_toast(ctx,"该压缩格式不支持更新");return};
            let mut remove=Vec::new();
            for p in paths{
                let Some((archive,member))=zip_target(&p) else{return};
                if archive!=file||member.as_os_str().is_empty(){return}
                remove.push(member);
            }
            prepare_zip(ctx,file,PathBuf::new(),vec![],remove);
            return;
        }
        let pane_id = ctx.state.current_tab().active_pane;
        let in_recycle_bin = ctx
            .state
            .current_tab()
            .pane(pane_id)
            .current_path
            .eq_ignore_ascii_case("shell:RecycleBinFolder");
        let is_perm = permanent || in_recycle_bin;
        let cnt = paths.len();
        if !is_perm {
            let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
            {
                let pane = ctx.state.current_tab().pane(pane_id);
                for (idx, row) in pane.entries.iter().enumerate() {
                    if paths.iter().any(|p| p == &row.full_path)
                        && let Some(rc) = ctx.renderer.rect_for_file_row(pane_id, idx)
                    {
                        rects.push(rc);
                    }
                }
            }
            ctx.state.spawn_delete_dissolve(&rects, false);
            if !rects.is_empty() {
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            set_toast(ctx, format!("正在移至回收站（{cnt} 项）…"));
            ctx.engine.send(WorkerCmd::Recycle { targets: paths });
            return;
        }
        // 永久删除先由工作线程取对象身份快照，用户确认前不发送删除命令、不隐藏条目、不启动动画。
        let tab_id = ctx.state.current_tab().id;
        let path = ctx.state.current_tab().pane(pane_id).current_path.clone();
        ctx.state.invalidate_delete_confirm();
        let seq = ctx.state.delete_confirm_seq;
        ctx.state.delete_prepare = Some(DeletePrepare { tab_id, pane: pane_id, path, seq, in_recycle: in_recycle_bin });
        tracing::info!(
            "delete_confirm request seq={seq} category={} count={cnt}",
            if in_recycle_bin { "recycle_permanent" } else { "shift_permanent" }
        );
        ctx.engine.send(WorkerCmd::PrepareDeleteConfirm { tab_id, pane: pane_id, seq, paths, in_recycle: in_recycle_bin });
    }

    // 用统一确认框展示永久删除的数量与代表项，默认焦点留在取消。
    fn open_delete_confirm_dialog(ctx: &mut AppContext, seq: u64, targets: &[crate::state::DeleteTarget], missing: usize, in_recycle: bool) {
        let title = if in_recycle {
            format!("从回收站永久删除 {} 项？", targets.len())
        } else if targets.len() == 1 {
            "永久删除此项目？".to_string()
        } else {
            format!("永久删除 {} 个项目？", targets.len())
        };
        let message = crate::state::delete_confirm_message(targets, missing, in_recycle);
        cancel_all_pointer_drags(ctx);
        let progress = TRANSFER_WIN_HWND.with(|slot| slot.get());
        if progress != 0 {
            unsafe { let _ = ShowWindow(HWND(progress as _), SW_HIDE); }
        }
        cancel_menu_request(ctx);
        ctx.state.closing_ctx_menu = false;
        ctx.state.active_popup = ActivePopup::None;
        sync_floating_ctx_menu(ctx);
        if ctx.state.main_hidden_for_transfer {
            ctx.state.main_hidden_for_transfer = false;
            unsafe { let _ = ShowWindow(ctx.hwnd, SW_RESTORE); }
        }
        ctx.state.clear_input_focus();
        ctx.state.active_popup = ActivePopup::ConflictModal;
        ctx.state.conflict_dialog.open_guarded(title, message, "永久删除");
        if motion_timer_ms(ctx.state.motion_level).is_none() {
            ctx.state.conflict_dialog.anim.snap(1.);
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        tracing::info!("delete_confirm shown seq={seq} count={} missing={missing} recycle={in_recycle}", targets.len());
    }

    // 处理确认框答复：取消直接收尾；确认时再次校验标签、窗格与目录，且只发送一次删除命令。
    fn finish_delete_confirm(ctx: &mut AppContext, choice: luma_ui::DialogHit) {
        let Some(pending) = ctx.state.delete_pending.take() else { return };
        let confirmed = choice == luma_ui::DialogHit::Confirm;
        let still_current = ctx.state.delete_confirm_seq == pending.seq && {
            let tab = ctx.state.current_tab();
            tab.id == pending.tab_id
                && tab.active_pane == pending.pane
                && tab.pane(pending.pane).current_path == pending.path
        };
        ctx.state.conflict_dialog.close();
        if ctx.state.active_popup == ActivePopup::ConflictModal {
            ctx.state.active_popup = ActivePopup::None;
        }
        if confirmed && still_current {
            let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
            {
                let pane = ctx.state.current_tab().pane(pending.pane);
                for (idx, row) in pane.entries.iter().enumerate() {
                    if pending.targets.iter().any(|t| t.path == row.full_path)
                        && let Some(rc) = ctx.renderer.rect_for_file_row(pending.pane, idx)
                    {
                        rects.push(rc);
                    }
                }
            }
            ctx.state.spawn_delete_dissolve(&rects, true);
            if !rects.is_empty() {
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            set_toast(ctx, format!("正在永久删除 {} 项…", pending.targets.len()));
            tracing::info!("delete_confirm confirmed seq={} count={}", pending.seq, pending.targets.len());
            ctx.engine.send(WorkerCmd::DeletePermanentVerified {
                request: pending.seq,
                targets: pending.targets,
                in_recycle: pending.in_recycle,
            });
        } else if confirmed {
            tracing::info!("delete_confirm stale seq={} stage=confirm", pending.seq);
        } else {
            tracing::info!("delete_confirm cancelled seq={}", pending.seq);
        }
        if ctx.state.conflicts.front().is_some() {
            show_next_conflict(ctx);
        } else {
            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        }
    }

    // 展示逐项失败清单；已有模态占用时留到下一次空档。
    fn maybe_show_delete_report(ctx: &mut AppContext) {
        if ctx.guarded_action.is_some() || ctx.tag_edit.is_some() || ctx.batch_edit.is_some() || ctx.state.delete_pending.is_some() || ctx.state.conflict_dialog.open {
            return;
        }
        let Some(report) = ctx.state.delete_report.clone() else { return };
        let failed = report.failures.len();
        let mut lines: Vec<String> = report
            .failures
            .iter()
            .take(8)
            .map(|f| format!("{}：{}", f.name, f.reason))
            .collect();
        if failed > 8 {
            lines.push(format!("…另有 {} 项失败", failed - 8));
        }
        lines.push("未删除的项目仍保留在列表中。".to_string());
        let verb = if report.permanent { "永久删除" } else { "移至回收站" };
        let title = format!("{verb}部分失败（成功 {} / 共 {} 项）", report.total.saturating_sub(failed), report.total);
        // 独立进度窗会盖住主窗上的失败清单，展示前先收起并恢复主窗。
        let progress = TRANSFER_WIN_HWND.with(|slot| slot.get());
        if progress != 0 {
            unsafe { let _ = ShowWindow(HWND(progress as _), SW_HIDE); }
        }
        if ctx.state.main_hidden_for_transfer {
            ctx.state.main_hidden_for_transfer = false;
            unsafe { let _ = ShowWindow(ctx.hwnd, SW_RESTORE); }
        }
        ctx.state.clear_input_focus();
        ctx.state.active_popup = ActivePopup::ConflictModal;
        ctx.state.conflict_dialog.open_warning(title, lines.join("\n"), "知道了");
        if motion_timer_ms(ctx.state.motion_level).is_none() {
            ctx.state.conflict_dialog.anim.snap(1.0);
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn missing_volume(path: &str, mask: u32) -> bool {
        let bytes = path.as_bytes();
        mask != 0 && bytes.get(1) == Some(&b':') && bytes[0].is_ascii_alphabetic()
            && mask & (1u32 << (bytes[0].to_ascii_uppercase() - b'A')) == 0
    }

    #[test]
    fn missing_volumes_preserve_unc_virtual_and_unknown_paths() {
        assert!(missing_volume("g:\\", 4));
        assert!(!missing_volume("C:\\", 4));
        assert!(!missing_volume("G:\\", 0));
        assert!(!missing_volume("shell:ThisPc", 4));
        assert!(!missing_volume(r"\\server\share", 4));
    }

    fn refresh_volumes(ctx: &mut AppContext) {
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        ctx.renderer.invalidate_volume_images();
        ctx.engine.cancel_dir_sizes();
        ctx.engine.send(WorkerCmd::InitPlaces);
        let mut removed = false;
        for tab in &mut ctx.state.tabs {
            for pane in [PaneId::Left, PaneId::Right] {
                if pane == PaneId::Right && !tab.dual_pane { continue; }
                let tab_id = tab.id;
                let p = tab.pane_mut(pane);
                p.size_requests.clear();
                if missing_volume(&p.current_path, mask) {
                    p.navigate_to("shell:ThisPc".to_string());
                    removed = true;
                } else if !p.current_path.eq_ignore_ascii_case("shell:ThisPc") || p.search_active {
                    continue;
                }
                let req_gen = ctx.state.next_req_gen;
                ctx.state.next_req_gen += 1;
                p.active_request_id = req_gen;
                p.start_loading();
                ctx.engine.send(WorkerCmd::Navigate {
                    tab_id, req_gen, pane, path: "shell:ThisPc".to_string(), select_file: None,
                });
            }
        }
        if ctx.state.has_any_loading_pane() { arm_loading_watchdog(ctx.hwnd); }
        if removed { set_toast(ctx, "外部设备已移除，已安全返回「此电脑」"); }
        if std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
            tracing::info!(drives = mask.count_ones(), "volume_images_invalidated");
        }
    }

    fn resume_pane(ctx: &mut AppContext, side: PaneId, snapshot: crate::handoff::Snapshot) {
        if !snapshot.query.is_empty() {
            tracing::debug!(target:"luma_files::handoff",?side,loaded=snapshot.loaded,"resume scoped search");
            send_search(ctx, side, snapshot.query.clone());
        }
        snapshot.queue(ctx.state.current_tab_mut().pane_mut(side));
    }

    fn resume_tab(ctx:&mut AppContext,payload:crate::MergeTabPayload) {
        let Some(panes)=payload.panes else{return};
        unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE); }
        let dual=ctx.state.current_tab().dual_pane;
        let key = normalize_path_key(&ctx.state.current_tab().pane(payload.active_pane).current_path);
        if ctx.state.active_view() != payload.view_mode {
            ctx.state.folder_view_overrides.insert(key,payload.view_mode);
        }
        ctx.state.sort_field=payload.sort_col;
        ctx.state.sort_asc=payload.sort_asc;
        let active=if dual{payload.active_pane}else{PaneId::Left};
        ctx.state.current_tab_mut().active_pane=active;
        for (side,snapshot) in [PaneId::Left,PaneId::Right].into_iter().zip(panes){
            if side==PaneId::Right && !dual{break}
            resume_pane(ctx, side, snapshot);
        }
        if let Some(id)=payload.receipt {
            let tab=ctx.state.current_tab();
            ctx.incoming.retain(|t|t.started.elapsed().as_secs()<15);
            ctx.incoming.push(IncomingTab{tab:tab.id, id, started:Instant::now(),
                expected:[Some(tab.left.active_request_id),dual.then_some(tab.right.active_request_id)], restored:[false;2]});
        }
        ctx.state.search_input.set_all(ctx.state.current_tab().active().search_query.clone(),false);
    }

    fn start_device_progress(hwnd: HWND, task: &crate::transfer_report::DeviceTask) {
        task.submit();
        start_transfer_progress(hwnd);
    }

    fn start_transfer_progress(hwnd: HWND) {
        unsafe { let _ = SetTimer(Some(hwnd), TIMER_TRANSFER_PROGRESS, 150, None); }
        repaint(hwnd);
    }

    fn send_navigate(ctx: &mut AppContext, pane: PaneId, path: String, select_file: Option<String>) {
        let tab_id = ctx.state.current_tab().id;
        let req_gen = ctx.state.next_req_gen;
        ctx.state.next_req_gen += 1;
        let before = ctx.state.current_tab().pane(pane);
        let same_dir = !before.pending_navigation && before.current_path.eq_ignore_ascii_case(&path);
        if same_dir && crate::state::gallery_page(&path).is_some(){crate::engine_worker::win::invalidate_gallery();}
        if same_dir && path.eq_ignore_ascii_case("shell:ThisPc") {
            ctx.renderer.invalidate_volume_images();
        }
        if !same_dir {
            let prev_path = if before.pending_navigation {
                before.prev_path.as_str()
            } else {
                before.current_path.as_str()
            };
            let prev_depth = crate::state::path_depth(prev_path);
            let next_depth = crate::state::path_depth(&path);
            let dir: i8 = match crate::state::gallery_direction(prev_path,&path).unwrap_or_else(||next_depth.cmp(&prev_depth)) {
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
            };
            let is_this_pc = path.eq_ignore_ascii_case("shell:ThisPc");
            // Queue depth-aware fly-in animation so the loaded list items fly in cleanly on PaneLoaded.
            ctx.state.nav_transition_dir = dir;
            ctx.state.pending_nav_anim = Some((dir, is_this_pc));
        } else {
            // Same-directory refresh (e.g. after delete/rename): NEVER replay whole-pane slide/fade!
            // Keep remaining rows rock-steady in place.
            ctx.state.pending_nav_anim = None;
            ctx.state.nav_transition_dir = 0;
            ctx.state.nav_axis_anim = shell_core::anim::SharedAxisAnim::settled();
        }
        let p = ctx.state.current_tab_mut().pane_mut(pane);
        p.active_request_id = req_gen;
        p.size_requests.clear();
        if !same_dir {
            p.reset_content();
            p.pending_navigation = true;
            p.entries.clear();
            p.start_loading();
            arm_loading_watchdog(ctx.hwnd);
        }
        ctx.engine.send(WorkerCmd::Navigate {
            tab_id,
            req_gen,
            pane,
            path,
            select_file,
        });
    }

    fn send_search(ctx: &mut AppContext, pane: PaneId, query: String) {
        let tab_id = ctx.state.current_tab().id;
        let req_gen = ctx.state.next_req_gen;
        ctx.state.next_req_gen += 1;
        let p = ctx.state.current_tab_mut().pane_mut(pane);
        p.active_request_id = req_gen;
        // 接收旧标签也不允许把目录搜索扩大到全部磁盘。
        let within_dir = Some(PathBuf::from(&p.current_path));
        p.content_pending = false;
        p.handoff = None;
        p.pending_navigation = false;
        p.error_message = None;
        p.search_active = !query.trim().is_empty();
        p.search_more = false;
        p.search_status = "搜索中…".into();
        p.structured_search = crate::search_expr::paged(&query, within_dir.as_deref());
        if p.structured_search {
            p.reset_content();
            p.entries.clear();
            p.clear_selection();
        }
        p.start_loading();
        arm_loading_watchdog(ctx.hwnd);
        ctx.engine.send(WorkerCmd::Search {
            tab_id,
            req_gen,
            pane,
            query,
            within_dir,
        });
    }

    fn preview_visible(state: &LumaFilesState) -> bool {
        (state.preview_open && !state.details_mode) || (state.active_popup == ActivePopup::QuickLookModal && !state.closing_quicklook)
    }

    fn refresh_registered_preview(ctx: &mut AppContext) {
        if !preview_visible(&ctx.state) {
            ctx.engine.registered.cancel();
            if matches!(ctx.state.preview, PreviewContentUi::Loading) {
                ctx.state.advance_preview();
                ctx.state.preview = PreviewContentUi::Empty;
            }
        } else if matches!(ctx.state.preview, PreviewContentUi::Empty)
            && ctx.state.current_tab().active().primary_selected.is_some()
        {
            request_primary_preview(ctx);
        } else if ctx.state.registered_preview.is_none()
            && !matches!(ctx.state.preview, PreviewContentUi::Image{pdf_page_count:Some(_),..})
            && !matches!(ctx.state.preview, PreviewContentUi::Empty | PreviewContentUi::Loading | PreviewContentUi::Folder { .. })
            && let Some(path) = ctx.state.current_tab().active().primary_selected.as_deref()
        {
            if !crate::state::is_archive_virtual_path(path) {
                ctx.engine.registered.request(ctx.state.preview_gen, std::path::Path::new(path));
            }
        }
    }

    fn sync_preview_for_active_tab(ctx: &mut AppContext) {
        // 此电脑搜索命中也是实际文件，按选中路径辨别驱动器和文件。
        trigger_preview_for_primary(ctx);
    }

    fn on_navigated(ctx: &mut AppContext) {
        unsafe {
            let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE);
        }
        ctx.state.breadcrumb_scroll_x = f32::INFINITY;
        ctx.state.search_input.set_all("", false);
        ctx.engine.registered.cancel();
        ctx.state.registered_preview = None;
        ctx.state.advance_preview();
        ctx.state.preview = PreviewContentUi::Empty;
        ctx.state.reset_preview_view();
        close_popup_animated(ctx);
    }

    fn trigger_preview_for_primary(ctx: &mut AppContext) {
        warm_active_selection(ctx);
        request_primary_preview(ctx);
    }

    fn request_primary_preview(ctx: &mut AppContext) {
        ctx.engine.registered.cancel();
        ctx.state.registered_preview = None;
        ctx.state.advance_preview();
        ctx.state.preview_pdf_page = 0;
        ctx.state.reset_preview_view();
        if !preview_visible(&ctx.state) {
            ctx.state.preview = PreviewContentUi::Empty;
            return;
        }
        if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
            let req_gen = ctx.state.preview_gen;
            ctx.state.preview = PreviewContentUi::Loading;
            if crate::state::drive_root(std::path::Path::new(&sel)).is_some() {
                let text = ctx.state.current_tab().active().entries.iter()
                    .find(|row| row.drive_root() == Some(sel.as_str()))
                    .map(|row| format!("{}\n{}\n{}", row.name, row.file_type, row.size_display))
                    .unwrap_or_else(|| format!("驱动器 {sel}"));
                ctx.state.preview = PreviewContentUi::Text { text, truncated: false };
                return;
            }
            let archive_folder = crate::state::is_archive_virtual_path(&sel)
                && ctx.state.current_tab().active().entries.iter()
                    .any(|row| row.is_dir && row.full_path == std::path::Path::new(&sel));
            ctx.engine.send(WorkerCmd::PreviewFile {
                epoch: ctx.state.preview_epoch.clone(),
                archive_folder,
                req_gen,
                path: PathBuf::from(sel),
                max_edge: 1440,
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
        // 测试环境显式要求完整动效时，不受客机系统动画开关降级。
        if std::env::var("LUMA_VM_MOTION").ok().as_deref() == Some("full") {
            return false;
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
            sync_floating_ctx_menu(c);
        }
    }

    fn motion_timer_ms(ml: crate::state::MotionLevel) -> Option<u32> {
        let eff = shell_core::anim::effective_motion_level().min(ml as u8);
        let b = shell_core::anim::MotionBudget::for_level(eff);
        if b.frame_interval_ms == 0 {
            None
        } else {
            Some(b.frame_interval_ms.max(6))
        }
    }

    thread_local! {
        static MOTION_INTERVAL: std::cell::Cell<(isize, u32)> = const { std::cell::Cell::new((0, 0)) };
    }

    fn kick_motion_timer(hwnd: HWND, ml: crate::state::MotionLevel) {
        if motion_timer_ms(ml).is_some() {
            let target = (hwnd.0 as isize, 8u32);
            if MOTION_INTERVAL.get() != target
                && unsafe { SetTimer(Some(hwnd), TIMER_SMOOTH_SCROLL, 8, None) } != 0
            {
                MOTION_INTERVAL.set(target);
            }
        }
    }

    fn trigger_click_ripple(
        ctx: &mut AppContext,
        x: f32,
        y: f32,
        hit_with_rect: Option<&(HitTarget, windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F)>,
    ) -> bool {
        use luma_ui::{RectF, click_feedback::ClickSurface, column_chooser::Command, open_with::Action};
        if motion_timer_ms(ctx.state.motion_level).is_none()
            || !luma_ui::current_motion_budget().allows_reveal_highlight
        {
            return false;
        }
        let point = (x, y);
        let frame = ctx.renderer.ink.borrow();
        let overlay = ctx.renderer.popup_contains(x, y);
        let mut base = RectF::new(0., 0., ctx.width, ctx.height);
        let mut surface = None;
        if let Some((target, rect)) = hit_with_rect {
            let mut r = RectF::new(rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top);
            let backdrop = matches!(target, HitTarget::ModalBackdrop | HitTarget::OpenWith(Action::Close)
                | HitTarget::ColumnCommand(Command::Cancel)) && r.w >= ctx.width - 1. && r.h >= ctx.height - 1.;
            if backdrop || matches!(target, HitTarget::ScrollbarTrack { .. } | HitTarget::SidebarScrollbarTrack { .. }
                | HitTarget::ColDivider { .. } | HitTarget::ExtraColDivider { .. }) {
                return false;
            }
            let row = match target {
                HitTarget::FileNameZone { pane, idx } | HitTarget::FileCheckbox { pane, idx }
                | HitTarget::FileRow { pane, idx } => Some((*pane, *idx)),
                _ => None,
            };
            if let Some((pane, idx)) = row {
                if let Some((l, t, right, bottom)) = ctx.renderer.rect_for_file_row(pane, idx) {
                    r = RectF::new(l, t, right - l, bottom - t);
                }
                if let Some(h) = ctx.renderer.hits.iter().find(|h| matches!(h.target, HitTarget::PaneBlank(p) if p == pane)) {
                    base = RectF::new(h.rect.left, h.rect.top, h.rect.right - h.rect.left, h.rect.bottom - h.rect.top);
                }
            }
            surface = match target {
                HitTarget::PaneBlank(_) => { base = r; None }
                HitTarget::PreviewTextArea => None,
                HitTarget::PreviewCopyText => Some(ClickSurface::new(r.inset(0., 2.), 5.)),
                HitTarget::FileRow { .. } | HitTarget::FileCheckbox { .. } | HitTarget::FileNameZone { .. }
                    | HitTarget::SidebarPlace(_) | HitTarget::ToggleSidebarGroup(_) | HitTarget::ToggleSidebarDir(_) =>
                    frame.visual(point, r, overlay, true).or_else(|| frame.visual(point, r, overlay, false)),
                HitTarget::ModalBody => Some(ClickSurface::new(r, match ctx.state.active_popup {
                    ActivePopup::OpenWithModal => 16.,
                    ActivePopup::CrossVolumeBackupsModal => 12.,
                    _ => 14.,
                })),
                HitTarget::ColumnCommand(Command::Toggle(_)) => {
                    let check = RectF::new(r.x + 9., r.y + 10., 17., 17.);
                    Some(if (r.h - (luma_ui::column_chooser::ROW - 2.)).abs() < 0.1 && check.contains(x, y) {
                        ClickSurface::new(check, 4.)
                    } else { ClickSurface::new(r, 8.) })
                }
                _ => {
                    let radius = match target {
                        HitTarget::WinMinimize | HitTarget::WinMaximize | HitTarget::WinClose => 0.,
                        HitTarget::Tab(_) => 8.,
                        HitTarget::CloseTab(_) | HitTarget::ClearSearch => 4.,
                        HitTarget::OpenWith(Action::Select(_)) => 9.,
                        HitTarget::ColumnCommand(Command::Focus) if r.h > 96. => 16.,
                        _ => 6.,
                    };
                    frame.visual(point, r, overlay, true)
                        .or_else(|| frame.visual(point, r, overlay, false))
                        .or_else(|| Some(ClickSurface::new(r, radius)))
                }
            };
        }
        let Some(selected) = frame.choose(point, overlay, surface, base) else { return false; };
        drop(frame);
        crate::ink::press(&mut ctx.state.ripples, point, selected);
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
        true
    }

    fn hint_for_hit_target(target: &HitTarget) -> &'static str {
        match target {
            HitTarget::NavBack => "后退到上一个目录 (Alt+Left)",
            HitTarget::NavForward => "前进到下一个目录 (Alt+Right)",
            HitTarget::NavUp => "返回上一级目录 (Alt+Up)",
            HitTarget::NavRefresh => "刷新当前目录 (F5)",
            HitTarget::ToggleNavPane => "切换左侧导航窗格",
            HitTarget::BtnToggleDetails => "详细信息窗格 (Alt+Shift+P)",
            HitTarget::BtnTogglePreview => "切换右侧预览窗格 (Alt+P)",
            HitTarget::SearchBox => "按名称、类型、时间、大小、作者和正文搜索，例：ext:pdf content:报价",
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

    fn transfer_accent_rgb(color: luma_ui::Rgba) -> u32 {
        let channel = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
        channel(color.r) | (channel(color.g) << 8) | (channel(color.b) << 16)
    }

    #[test]
    fn transfer_accent_matches_gdi_colorref_channel_order() {
        assert_eq!(transfer_accent_rgb(luma_ui::Rgba::from_u8(0x12, 0x34, 0x56, 255)), 0x0056_3412);
    }

    unsafe extern "system" fn transfer_progress_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if let Some(result) = luma_ui::touch::handle(hwnd, msg, wparam, lparam, luma_ui::touch::Mode::Tap) {
            return result;
        }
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
                let theme=crate::appearance::palette();
                let rgb=|color|windows::Win32::Foundation::COLORREF(transfer_accent_rgb(color));
                unsafe {
                    let bg = CreateSolidBrush(rgb(theme.window_bg));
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
                        let accent = transfer_accent_rgb(crate::appearance::palette().accent);
                        let old_f = SelectObject(hdc, hfont_bold.into());
                        let title_col = if bp.failed_reason.is_some() {
                            rgb(theme.danger)
                        } else if bp.paused {
                            rgb(theme.warning)
                        } else if bp.finished && !bp.cancelled {
                            rgb(theme.success)
                        } else {
                            rgb(theme.text_primary)
                        };
                        let _ = SetTextColor(hdc, title_col);
                        let mut r_title = windows::Win32::Foundation::RECT { left: 16, top: 10, right: w - 16, bottom: 32 };
                        let mut w_title: Vec<u16> = bp.title.encode_utf16().collect();
                        let _ = DrawTextW(hdc, &mut w_title, &mut r_title, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                        SelectObject(hdc, hfont_ui.into());
                        let _ = SetTextColor(hdc, rgb(theme.text_secondary));
                        let mut r_sub = windows::Win32::Foundation::RECT { left: 16, top: 34, right: w - 16, bottom: 52 };
                        let mut w_sub: Vec<u16> = bp.source_dest_label.encode_utf16().collect();
                        let _ = DrawTextW(hdc, &mut w_sub, &mut r_sub, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                        // Progress bar
                        let bar_l = 16;
                        let bar_t = 58;
                        let bar_r = w - 16;
                        let bar_b = 68;
                        let track_br = CreateSolidBrush(rgb(theme.toggle_off_track));
                        let track_pen = CreatePen(PS_SOLID, 1, rgb(theme.toggle_off_track));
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
                                rgb(theme.danger)
                            } else if bp.paused {
                                rgb(theme.warning)
                            } else if bp.finished && !bp.cancelled {
                                rgb(theme.success)
                            } else {
                                windows::Win32::Foundation::COLORREF(accent)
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
                            let _ = SetTextColor(hdc, rgb(theme.danger));
                            err.clone()
                        } else if let Some(ref hint) = bp.stall_hint {
                            let _ = SetTextColor(hdc, rgb(theme.warning));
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
                            let g_bg = CreateSolidBrush(rgb(theme.sidebar_bg));
                            let g_pen = CreatePen(PS_SOLID, 1, rgb(theme.toggle_off_track));
                            let ob = SelectObject(hdc, g_bg.into());
                            let op = SelectObject(hdc, g_pen.into());
                            let _ = RoundRect(hdc, gl, gt, gr, gb, 8, 8);

                            // Subtle mid horizontal grid line
                            let grid_pen = CreatePen(PS_SOLID, 1, rgb(theme.sidebar_bg.lerp(theme.text_secondary,0.14)));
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

                                let area_br = CreateSolidBrush(rgb(theme.sidebar_bg.lerp(theme.accent,0.18)));
                                let area_pen = CreatePen(PS_SOLID, 1, rgb(theme.sidebar_bg.lerp(theme.accent,0.18)));
                                SelectObject(hdc, area_br.into());
                                SelectObject(hdc, area_pen.into());
                                let _ = Polygon(hdc, &poly);
                                let _ = DeleteObject(area_br.into());
                                let _ = DeleteObject(area_pen.into());

                                let line_pen = CreatePen(PS_SOLID, 2, rgb(theme.accent));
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
                            let _ = SetTextColor(hdc, rgb(theme.text_primary));
                            let spd_lbl = format!(
                                "瞬时 {}/s · 平均 {}/s",
                                format_bytes_adaptive(bp.speed_bps),
                                format_bytes_adaptive(bp.avg_speed_bps)
                            );
                            let mut r_sl = windows::Win32::Foundation::RECT { left: gl + 8, top: gt + 4, right: gr - 90, bottom: gt + 20 };
                            let mut w_sl: Vec<u16> = spd_lbl.encode_utf16().collect();
                            let _ = DrawTextW(hdc, &mut w_sl, &mut r_sl, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);

                            let _ = SetTextColor(hdc, rgb(theme.text_secondary));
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
                            let border_c = if is_f { accent } else if is_h || is_p { 0x008A_7A6C } else { 0x0058_4D44 };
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
                            let _ = SetTextColor(hdc, rgb(theme.text_primary));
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
                                if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() {
                                    ctx.engine.toggle_pause_transfer();
                                }
                            });
                        } else if x >= w - 108 && x <= w - 16 {
                            APP.with(|cell| {
                                if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() {
                                    ctx.engine.cancel_active_transfer();
                                }
                            });
                        }
                    } else if x >= w - 236 && x <= w - 116 && bp.failed_reason.is_none() && !bp.cancelled {
                        if let Some(dest) = bp.dest_dir {
                            let mut navigated = false;
                            APP.with(|cell| {
                                if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(ctx) = guard.as_mut()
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
                                APP.with(|cell| { if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() { ctx.engine.toggle_pause_transfer(); } });
                            } else if foc == 2 {
                                APP.with(|cell| { if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() { ctx.engine.cancel_active_transfer(); } });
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
                    hIcon: luma_ui::application_icon().unwrap_or_default(),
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
                    luma_ui::set_window_icons(hw);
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
        let layout = luma_ui::tab_bar::compute_tab_strip_layout(strip_w,n,ctx.state.tab_scroll_x);
        let (gap,tw,max_scroll) = (layout.tab_gap,layout.tab_width,layout.max_scroll_x);
        let mut sx = layout.clamped_scroll_x;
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

    fn reject_transfer(ctx: &mut AppContext, reason: &'static str) {
        tracing::debug!("luma-files rejected transfer: {reason}");
        set_toast(ctx, reason);
    }

    fn paste_files(ctx: &mut AppContext) {
        let dest_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
        if let Some((sources, is_move)) = read_files_from_system_clipboard(ctx.hwnd) {
            start_copy_or_move(ctx, sources, dest_dir, is_move);
            return;
        }
        if let Ok(inspection) = file_engine::interop::inspect_clipboard() {
            if !inspection.real_paths.is_empty() {
                let dest_ok = dest_dir.is_absolute()
                    && dest_dir.is_dir()
                    && !dest_dir.to_string_lossy().to_ascii_lowercase().starts_with("shell:");
                if dest_ok {
                    let filtered: Vec<PathBuf> = inspection
                        .real_paths
                        .into_iter()
                        .filter(|s| {
                            s.is_absolute()
                                && s.parent() != Some(dest_dir.as_path())
                                && !dest_dir.starts_with(s)
                        })
                        .collect();
                    if !filtered.is_empty() {
                        start_copy_or_move(ctx, filtered, dest_dir, false);
                    }
                    return;
                }
            }
            if inspection.has_virtual
                && dest_dir.is_absolute()
                && dest_dir.is_dir()
                && !dest_dir.to_string_lossy().to_ascii_lowercase().starts_with("shell:")
            {
                paste_virtual_clipboard(ctx, dest_dir);
                return;
            }
        }
        if !ctx.state.clipboard_paths.is_empty() {
            let sources = ctx.state.clipboard_paths.clone();
            let is_move = ctx.state.clipboard_cut;
            if start_copy_or_move(ctx, sources, dest_dir, is_move) && is_move {
                ctx.state.clipboard_paths.clear();
                ctx.state.clipboard_cut = false;
            }
        }
    }

    fn clipboard_file_sources(ctx: &AppContext) -> Option<Vec<PathBuf>> {
        if let Some((sources, _)) = read_files_from_system_clipboard(ctx.hwnd)
            && !sources.is_empty()
        {
            return Some(sources);
        }
        if let Ok(inspection) = file_engine::interop::inspect_clipboard()
            && !inspection.real_paths.is_empty()
        {
            return Some(inspection.real_paths);
        }
        (!ctx.state.clipboard_paths.is_empty()).then(|| ctx.state.clipboard_paths.clone())
    }

    fn start_create_shortcuts(
        ctx: &mut AppContext,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        category: &'static str,
    ) -> bool {
        if sources.is_empty() {
            return false;
        }
        let started = Instant::now();
        let count = sources.len();
        let dest_ok = dest_dir.is_dir()
            && dest_dir.is_absolute()
            && !dest_dir.to_string_lossy().to_ascii_lowercase().starts_with("shell:");
        if !dest_ok {
            tracing::info!(
                "shortcut_request category={category} count={count} allowed=link accepted=false code=3 elapsed_ms={}",
                started.elapsed().as_millis() as u64
            );
            reject_transfer(ctx, "当前位置不支持创建快捷方式。");
            return false;
        }
        set_toast(ctx, format!("正在创建快捷方式（{count} 项）…"));
        tracing::info!(
            "shortcut_request category={category} count={count} allowed=link accepted=true elapsed_ms={}",
            started.elapsed().as_millis() as u64
        );
        ctx.engine.send(WorkerCmd::CreateShortcuts {
            category,
            sources,
            dest_dir,
        });
        true
    }

    fn paste_shortcuts(ctx: &mut AppContext, category: &'static str) {
        let dest_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
        let Some(sources) = clipboard_file_sources(ctx) else {
            set_toast(ctx, "剪贴板中没有可创建快捷方式的文件");
            tracing::info!("shortcut_request category={category} count=0 allowed=link accepted=false code=-1");
            return;
        };
        start_create_shortcuts(ctx, sources, dest_dir, category);
    }

    fn start_copy_or_move_effect(
        ctx: &mut AppContext,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        effect: DragEffect,
        category: &'static str,
    ) -> bool {
        let started = Instant::now();
        let count = sources.len();
        let result = match effect {
            DragEffect::Link => start_create_shortcuts(ctx, sources, dest_dir, category),
            DragEffect::Copy | DragEffect::Move => {
                let moved = effect == DragEffect::Move && zip_target(&dest_dir).is_none();
                start_copy_or_move(ctx, sources, dest_dir, moved)
            }
        };
        tracing::info!(
            "drag_drop category={category} count={count} allowed=copy,move,link effect={} accepted={result} elapsed_ms={}",
            effect.as_str(),
            started.elapsed().as_millis() as u64
        );
        result
    }

    fn start_copy_or_move(ctx: &mut AppContext, sources: Vec<PathBuf>, dest_dir: PathBuf, is_move: bool) -> bool {
        if sources.is_empty() {
            return false;
        }
        if crate::state::portable_path(&dest_dir.to_string_lossy())||sources.iter().any(|p|crate::state::portable_path(&p.to_string_lossy())){
            if is_move {set_toast(ctx,"便携设备仅支持复制，源项目会保留");return false;}
            let Some(task) = ctx.state.device_task.begin(sources.len(), false) else {
                set_toast(ctx, "设备操作尚未结束，可从「更多」查看或取消");
                return false;
            };
            start_device_progress(ctx.hwnd, &task);
            ctx.engine.send(WorkerCmd::Portable{paths:sources,dest:Some(dest_dir),owner:ctx.hwnd.0 as isize,task});
            set_toast(ctx,"正在核对设备项目，可从底栏取消复制");return true;
        }
        if let Some((file,prefix))=zip_target(&dest_dir){
            if is_move{set_toast(ctx,"ZIP 只接受复制，请用 Ctrl+C 或按住 Ctrl 拖动");return false}
            return prepare_zip(ctx,file,prefix,sources,vec![]);
        }
        if crate::state::is_archive_virtual_path(&dest_dir.to_string_lossy()){set_toast(ctx,"该压缩格式暂不支持写入");return false}
        let sources = match TransferSources::new(sources) {
            Ok(sources) => sources,
            Err(reason) => {
                reject_transfer(ctx, reason);
                return false;
            }
        };
        let total = sources.as_slice().len() as u64;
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
        true
    }

    fn grid_viewport(ctx: &AppContext, id: PaneId) -> (f32, f32) {
        luma_ui::toolbar::file_viewport(ctx.width, ctx.height, ctx.state.sidebar_width_anim.value,
            ctx.state.preview_width_anim.value, ctx.state.dual_split_anim.value,
            ctx.state.current_tab().dual_pane, id == PaneId::Left)
    }

    fn reflow_revealed_file(ctx: &mut AppContext) {
        let Some((id, side, path, scroll, previous)) = &ctx.reveal_anchor else { return };
        let tab = ctx.state.current_tab();
        let pane = tab.active();
        // 用户切换、滚动或重新选择后，尺寸变化不再拉回旧位置。
        if tab.id != *id || tab.active_pane != *side || pane.primary_selected.as_ref() != Some(path)
            || (pane.scroll_target_y - scroll).abs() > 0.5 || ctx.scrollbar_drag.is_some() {
            ctx.reveal_anchor = None;
            return;
        }
        if grid_viewport(ctx, *side) == *previous { return; }
        let Some((_, side, path, _, _)) = ctx.reveal_anchor.take() else { return };
        ensure_path_visible_in_pane(ctx, ctx.state.active_tab_idx, side, &path);
        let p = ctx.state.current_tab().active();
        ctx.reveal_anchor = Some((ctx.state.current_tab().id, side, path, p.scroll_target_y, grid_viewport(ctx, side)));
    }

    fn choose_file_view(ctx: &mut AppContext, next: ViewStyle) {
        let old = ctx.state.active_view();
        let ti = ctx.state.active_tab_idx;
        let side = ctx.state.current_tab().active_pane;
        let pane = ctx.state.current_tab().active();
        let key = normalize_path_key(&pane.current_path);
        if ctx.state.folder_view_overrides.get(&key) == Some(&next) { return; }
        let layout = ctx.state.row_layout(pane, old);
        let anchor = pane.selection_anchor.filter(|&i| i < layout.count()).map(|i| layout.original(i));
        let primary = pane.primary_selected.clone();
        tracing::debug!(target: "luma_files::template", ?old, ?next, "选择文件夹视图");
        ctx.state.folder_view_overrides.insert(key.clone(), next);
        check_saved(ctx, crate::config::update_folder_view_atomic(&key, next));
        if old == next { return; }
        ctx.state.kb_focus_idx = None;
        ctx.state.trigger_view_anim(old);
        let layout = ctx.state.row_layout(ctx.state.current_tab().active(), next);
        let p = ctx.state.current_tab_mut().active_mut();
        p.selection_anchor = anchor.and_then(|original| layout.position(original));
        p.scroll_target_y = p.scroll_y;
        if let Some(path) = primary { ensure_path_visible_in_pane(ctx, ti, side, &path); }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn move_keyboard_selection(ctx: &mut AppContext, delta: isize, jump_end: Option<bool>, extend: bool) {
        let pane_id = ctx.state.current_tab().active_pane;
        let pane = ctx.state.current_tab().pane(pane_id);
        let style = ctx.state.pane_view(pane);
        let layout = ctx.state.row_layout(pane, style);
        let count = layout.count();
        if count == 0 {
            return;
        }
        let current = pane.primary_selected.as_deref().and_then(|sel| {
            let same = |i: usize| pane.entries[layout.original(i)].full_path.to_string_lossy() == sel;
            pane.selection_anchor.filter(|&i| i < count && same(i))
                .or_else(|| (0..count).position(same))
        });
        let cur_pos = current.unwrap_or(0);
        let (grid_w, grid_h) = grid_viewport(ctx, pane_id);
        let grid = style.grid(grid_w);
        let devices = ctx.state.device_grid(&layout, grid_w);
        let rows = luma_ui::file_grid::FileRows::new(grid_h, style == ViewStyle::Details, layout.row_height, layout.height);
        let motion = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8) != 0;
        let next_pos = match jump_end {
            Some(false) => 0,
            Some(true) => count - 1,
            None if grid.is_some() => {
                use luma_ui::file_grid::GridKey;
                let key = match delta {
                    -10 => GridKey::PageUp,
                    10 => GridKey::PageDown,
                    -2 => GridKey::Left,
                    2 => GridKey::Right,
                    -1 => GridKey::Up,
                    _ => GridKey::Down,
                };
                devices.as_ref().and_then(|g| g.next(current, grid_h, key))
                    .or_else(|| grid.and_then(|g| g.next(current, count, grid_h, key))).unwrap_or(cur_pos)
            }
            None => {
                let step = if delta.abs() == 10 { delta.signum() * rows.page_rows() } else { delta };
                (cur_pos as isize + step).clamp(0, (count - 1) as isize) as usize
            }
        };
        let target_path = pane.entries[layout.original(next_pos)].full_path.to_string_lossy().into_owned();
        let p = ctx.state.current_tab_mut().pane_mut(pane_id);
        if extend {
            let anchor = p.selection_anchor.unwrap_or(cur_pos).min(count - 1);
            p.selection_anchor = Some(anchor);
            let lo = anchor.min(next_pos);
            let hi = anchor.max(next_pos);
            p.selected_paths.clear();
            for pos in lo..=hi {
                p.selected_paths.insert(p.entries[layout.original(pos)].full_path.to_string_lossy().into_owned());
            }
            p.primary_selected = Some(target_path);
        } else {
            p.selected_paths.clear();
            p.selected_paths.insert(target_path.clone());
            p.primary_selected = Some(target_path);
            p.selection_anchor = Some(next_pos);
        }
        if let Some(grid) = grid {
            p.scroll_y = devices.as_ref().map_or_else(|| grid.reveal(next_pos, count, p.scroll_y, grid_h),
                |g| g.reveal(next_pos, p.scroll_y, grid_h));
            p.scroll_target_y = p.scroll_y;
            ctx.state.kb_focus_idx = None;
            trigger_preview_for_primary(ctx);
            return;
        }
        let row_top = layout.row_top(layout.original(next_pos)).unwrap_or(next_pos as f32 * layout.row_height);
        let target = rows.reveal(row_top, p.scroll_target_y);
        p.scroll_y = rows.start(p.scroll_y, target, motion);
        p.scroll_target_y = target;
        if p.scroll_y != target { kick_motion_timer(ctx.hwnd, ctx.state.motion_level); }
        trigger_preview_for_primary(ctx);
    }


    fn submit_tags(ctx: &mut AppContext, change: Option<tags::Change>) {
        if ctx.tag_job.is_some() {
            if change.is_some() { set_toast(ctx, "标记正在更新，请稍后重试"); }
            return;
        }
        if unsafe { SetTimer(Some(ctx.hwnd), TIMER_TAGS, 32, None) } == 0 {
            set_toast(ctx, "无法启动标记更新");
            return;
        }
        tracing::debug!(write = change.is_some(), "files tags submitted");
        match tags::submit(change) {
            Ok(rx) => ctx.tag_job = Some(rx),
            Err(e) => {
                unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_TAGS); }
                set_toast(ctx, e);
            }
        }
    }

    fn poll_tags(ctx: &mut AppContext) -> bool {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &ctx.tag_job else { return false };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("标记任务已中断，请刷新".into()),
            Ok(reply) => reply,
        };
        ctx.tag_job = None;
        unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_TAGS); }
        tracing::debug!(ok = result.is_ok(), "files tags completed");
        match result {
            Ok((store, message)) => {
                ctx.state.install_tags(store);
                prune_filtered_tabs(ctx);
                if !message.is_empty() { set_toast(ctx, message); }
            }
            Err(e) => set_toast(ctx, e),
        }
        true
    }

    fn reveal_tags(ctx: &mut AppContext) {
        if let Some(header) = ctx.renderer.hits.iter().find(|hit| matches!(
            hit.target, HitTarget::TagAction(luma_ui::file_tags::TagAction::Toggle)
        )) {
            let bottom = ctx.renderer.sidebar_rect.3;
            ctx.state.sidebar_scroll_y += (header.rect.bottom + 100. - bottom).max(0.);
        }
    }

    fn tag_sidebar(ctx: &mut AppContext, action: luma_ui::file_tags::TagAction<crate::state::FileTag>) {
        use luma_ui::file_tags::TagAction::*;
        match action {
            Toggle => {
                ctx.state.toggle_sidebar_group(crate::state::SidebarGroup::Tags);
                if !ctx.state.tags_collapsed {reveal_tags(ctx);}
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                return;
            }
            Filter(_) | ClearFilter => {
                ctx.state.tag_filter = match action {
                    Filter(tag) if ctx.state.tag_filter != Some(tag) => Some(tag),
                    _ => None,
                };
                let pane = ctx.state.current_tab_mut().active_mut();
                pane.scroll_y = 0.;
                pane.scroll_target_y = 0.;
                prune_filtered_tabs(ctx);
                return;
            }
            _ => {}
        }
        if ctx.tag_job.is_some() {
            set_toast(ctx, "标记正在更新，请稍后重试");
            return;
        }
        let paths = || selected_path_list(ctx).into_iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let edit = match action {
            Assign(_) | ClearSelection => {
                let tag = if let Assign(t) = action { Some(t) } else { None };
                let selected = paths();
                submit_tags(ctx, Some(tags::Change::Assign(selected, tag)));
                return;
            }
            Create => {
                let selected = paths();
                let confirm = if selected.is_empty() { "创建" } else { "创建并应用" };
                ctx.state.conflict_dialog.open_prompt("新建 Luma 标记",
                    "每个路径一个标记，不改写 System.Keywords", "标记名称，最多 24 字", "", confirm);
                tags::Edit::Create(selected)
            }
            Rename(tag) => {
                let old = ctx.state.tag_catalog.label(tag).to_owned();
                ctx.state.conflict_dialog.open_prompt("重命名标记", "所有使用该标记的项目将同步更新",
                    "标记名称，最多 24 字", &old, "保存");
                tags::Edit::Rename(tag, old)
            }
            Delete(tag) => {
                let old = ctx.state.tag_catalog.label(tag).to_owned();
                let count = ctx.state.tags.values().filter(|&&v| v == tag).count();
                ctx.state.conflict_dialog.open_guarded("删除 Luma 标记？",
                    format!("「{old}」\n将移除 {count} 个项目的标记，文件保持原样"), "删除标记");
                tags::Edit::Delete(tag, old, count)
            }
            _ => return,
        };
        ctx.tag_edit = Some(edit);
        ctx.pending_high_surrogate = None;
        ctx.state.conflict_dialog.enable_prompt_editing();
        ctx.state.active_popup = ActivePopup::ConflictModal;
        ctx.state.clear_input_focus();
        if motion_timer_ms(ctx.state.motion_level).is_none() {
            ctx.state.conflict_dialog.anim.snap(1.);
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn finish_tag_prompt(ctx: &mut AppContext, choice: luma_ui::DialogHit) {
        let Some(edit) = &ctx.tag_edit else { return };
        let request = if choice == luma_ui::DialogHit::Confirm {
            let dialog = &mut ctx.state.conflict_dialog;
            let text = dialog.prompt_input.as_ref().map(|f| f.text.as_str()).unwrap_or_default();
            match edit.request(text, &ctx.state.tag_catalog) {
                Ok(action) => Some(action),
                Err(error) => {
                    dialog.message = error;
                    return;
                }
            }
        } else { None };
        ctx.pending_high_surrogate = None;
        ctx.tag_edit = None;
        show_next_conflict(ctx);
        if let Some(change) = request {
            if matches!(&change, tags::Change::Create(..)) {
                ctx.state.tags_collapsed = false;
                reveal_tags(ctx);
            }
            submit_tags(ctx, Some(change));
        }
    }

    fn change_pin(ctx:&mut AppContext,path:String,file:bool) {
        if !std::path::Path::new(&path).is_absolute(){return;}
        let remove=ctx.state.is_pinned(&path);
        let mut next=None;
        let saved=crate::config::update_views(|store|{
            store.quick.toggle(crate::daily::Pin{path,file},remove);
            next=Some(store.quick.clone());
        });
        if check_saved(ctx,saved) && let Some(next)=next {
            ctx.state.quick.config=next;ctx.state.rebuild_quick();
            refresh_panes_at_dir(ctx,std::path::Path::new("shell:Home"));
            tracing::debug!(target:"luma_files::daily",remove,file,"pin");
            set_toast(ctx,match (remove,file){(true,true)=>"已取消收藏",(true,false)=>"已取消固定",(false,true)=>"已收藏到快速访问",(false,false)=>"已固定到快速访问"});
        }
    }

    fn move_pin(ctx:&mut AppContext,path:&str,index:usize){
        let state=&ctx.state;
        let mut order:Vec<_>=state.sidebar_places.iter().filter(|p|state.is_pinned(&p.path)).map(|p|normalize_path_key(&p.path)).collect();
        let Some(from)=order.iter().position(|k|*k==normalize_path_key(path)) else{return};
        let key=order.remove(from);
        order.insert(index.min(order.len()),key);
        let saved=crate::config::update_views(|store|store.quick.order=order.clone());
        if check_saved(ctx,saved){ctx.state.quick.config.order=order;ctx.state.rebuild_quick();}
    }

    fn sheet_input(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        use luma_ui::sheet_grid::{Key,Scroll};
        if !matches!(msg,WM_LBUTTONDOWN|WM_MOUSEMOVE|WM_LBUTTONUP|WM_CANCELMODE|WM_CAPTURECHANGED|WM_KILLFOCUS|WM_KEYDOWN) {
            return false;
        }
        let (mut capture,mut release)=(false,false);
        let handled=APP.with(|cell|{
            let Ok(mut app)=cell.try_borrow_mut() else{return false};
            let Some(ctx)=app.as_mut() else{return false};
            let large=ctx.state.active_popup==ActivePopup::QuickLookModal;
            let ready=if large{!ctx.state.modal_anim.active && !ctx.state.closing_quicklook}
                else{ctx.state.active_popup==ActivePopup::None && ctx.state.preview_open && !ctx.state.details_mode};
            let index=usize::from(large);
            let available=ready && matches!(ctx.state.displayed_preview(),PreviewContentUi::Table{..})
                && ctx.state.sheet_cursor.pending.is_none();
            if let Some(old)=ctx.sheet_drag && (old!=index || !available ||
                !ctx.state.sheet_grids[old].get_mut().dragging() ||
                matches!(msg,WM_KILLFOCUS|WM_CAPTURECHANGED|WM_CANCELMODE|WM_KEYDOWN|WM_LBUTTONDOWN)) {
                ctx.state.sheet_grids[old].get_mut().release();
                ctx.sheet_drag=None;
                release=msg!=WM_CAPTURECHANGED;
                return msg==WM_LBUTTONUP;
            }
            if !available {return false;}
            let action=if msg==WM_KEYDOWN{
                if (!large && (!ctx.state.preview_focused || ctx.state.input_focus!=InputFocus::None))
                    || ctx.ime_composing || is_alt_down() || is_shift_down(){return false;}
                let ctrl=is_ctrl_down();
                if ctrl && wp.0==0x43{
                    if lp.0&(1<<30)==0{
                        dispatch_hit_target(ctx,HitTarget::SheetAction(luma_ui::sheet_grid::Action::Copy),0.,0.);
                    }
                    return true;
                }
                let key=match wp.0 as u16 {
                    0x25=>Key::Left,0x27=>Key::Right,0x26=>Key::Up,0x28=>Key::Down,
                    0x21=>Key::PageUp,0x22=>Key::PageDown,0x24=>Key::Home,0x23=>Key::End,
                    _=>return false
                };
                let PreviewContentUi::Table{rows,..}=&ctx.state.preview else{return false};
                let pos=ctx.state.sheet_grids[index].get_mut().navigate(
                    &mut ctx.state.sheet_cursor,key,ctrl,rows.height(),rows.width());
                pos.map(Scroll::Vertical)
            }else{
                if msg!=WM_LBUTTONDOWN && ctx.sheet_drag.is_none(){return false;}
                let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
                let grid=ctx.state.sheet_grids[index].get_mut();
                let action=grid.scroll(x,y,msg==WM_LBUTTONDOWN);
                if msg==WM_LBUTTONDOWN && action.is_some(){
                    ctx.sheet_drag=Some(index);
                    capture=true;
                }
                if msg==WM_LBUTTONUP{
                    grid.release();
                    ctx.sheet_drag=None;
                    release=true;
                }
                action
            };
            let Some(action)=action else{return release};
            ctx.state.preview_focused=true;
            match action{
                Scroll::Vertical(y) if large=>ctx.state.quick_look_scroll_y=y,
                Scroll::Vertical(y)=>{
                    ctx.state.preview_scroll_y=y;
                    ctx.state.preview_scroll_target_y=y;
                }
                Scroll::Horizontal(c)=>ctx.state.sheet_cursor.column=c,
            }
            if msg!=WM_MOUSEMOVE{
                tracing::debug!(target:"luma_files::workbook",large,?action,cell=?ctx.state.sheet_cursor.selected,"网格导航");
            }
            kick_motion_timer(hwnd,ctx.state.motion_level);
            true
        });
        unsafe{if capture{let _=SetCapture(hwnd);}if release{let _=ReleaseCapture();}}
        if handled||release{repaint(hwnd);}
        handled
    }

    fn reading_input(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->bool{
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        use luma_ui::document::ViewAction;
        if !matches!(msg,WM_LBUTTONDOWN|WM_LBUTTONDBLCLK|WM_MOUSEMOVE|WM_LBUTTONUP|WM_MOUSEWHEEL|WM_KEYDOWN|WM_CAPTURECHANGED|WM_CANCELMODE|WM_KILLFOCUS){return false}
        let mut capture=false;
        let mut release=false;
        let handled=APP.with(|cell|{
            let Ok(mut app)=cell.try_borrow_mut() else{return false};
            let Some(ctx)=app.as_mut() else{return false};
            let ready=ctx.state.active_popup==ActivePopup::QuickLookModal && !ctx.state.closing_quicklook
                && matches!(ctx.state.displayed_preview(),PreviewContentUi::Image{..});
            let animate=shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8)>0;
            let view=ctx.state.page_view.get_mut();
            if view.captured() && (!ready || matches!(msg,WM_CAPTURECHANGED|WM_CANCELMODE|WM_KILLFOCUS|WM_KEYDOWN)){
                view.cancel();release=msg!=WM_CAPTURECHANGED;
            }
            if !ready || ctx.state.modal_anim.active{return false}
            let mut pt=POINT{x:lp.0 as i16 as i32,y:(lp.0>>16) as i16 as i32};
            if msg==WM_MOUSEWHEEL{unsafe{let _=ScreenToClient(hwnd,&mut pt);}}
            let (x,y)=(pt.x as f32,pt.y as f32);
            let old=view.scale();
            match msg{
                WM_MOUSEWHEEL=>{view.wheel(x,y,(wp.0>>16) as i16 as f32,is_ctrl_down(),is_shift_down(),animate);}
                WM_LBUTTONDOWN|WM_LBUTTONDBLCLK=>{
                    if !view.down(x,y,msg==WM_LBUTTONDBLCLK,animate){return false}
                    capture=view.captured();
                }
                WM_MOUSEMOVE if view.captured()=>{ctx.state.hover_pos=(x,y);view.pan(x,y);}
                WM_LBUTTONUP if view.captured()=>{view.up(x,y,animate);release=true;}
                WM_KEYDOWN if is_ctrl_down() && !ctx.ime_composing=>{
                    let a=match wp.0{0xBB|0x6B=>ViewAction::Larger,0xBD|0x6D=>ViewAction::Smaller,0x30|0x60=>ViewAction::Fit,_=>return false};
                    view.action(a,animate);
                }
                _=>return false,
            }
            if old!=view.scale(){tracing::debug!(target:"luma_files::pages",zoom=view.scale(),"reading");}
            kick_motion_timer(hwnd,ctx.state.motion_level);
            true
        });
        unsafe{if capture{let _=SetCapture(hwnd);}if release{let _=ReleaseCapture();}}
        if handled||release{repaint(hwnd);}
        handled
    }

    fn pin_input(hwnd:HWND,msg:u32,lp:LPARAM)->bool{
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        if !matches!(msg,WM_LBUTTONDOWN|WM_MOUSEMOVE|WM_LBUTTONUP|WM_CANCELMODE|WM_CAPTURECHANGED|WM_KILLFOCUS){return false}
        let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
        let mut capture=false;let mut release=false;
        let handled=APP.with(|cell|{
            let Ok(mut app)=cell.try_borrow_mut() else{return false};
            let Some(ctx)=app.as_mut() else{return false};
            if msg==WM_LBUTTONDOWN && ctx.state.active_popup==ActivePopup::None && ctx.state.input_focus==InputFocus::None
                && let Some(HitTarget::SidebarPlace(p))=ctx.renderer.hit_test(x,y)
                && ctx.state.is_pinned(&p){
                ctx.state.quick.dragging=Some((p,x,y,false));
                ctx.state.pressed_pos=Some((x,y));
                capture=true;return true;
            }
            let Some((path,x0,y0,moved))=ctx.state.quick.dragging.take() else{return false};
            ctx.state.quick.drop_at=None;
            let moving=moved||(x-x0).abs()+(y-y0).abs()>6.;
            if matches!(msg,WM_MOUSEMOVE|WM_LBUTTONUP) && ctx.state.active_popup==ActivePopup::None {
                let to=match ctx.renderer.hit_test(x,y) {
                    Some(HitTarget::SidebarPlace(p))=>ctx.state.sidebar_places.iter().position(|r|r.path==p),
                    _=>None
                };
                if msg==WM_MOUSEMOVE {
                    ctx.state.hover_pos=(x,y);ctx.state.quick.drop_at=to;
                    ctx.state.quick.dragging=Some((path,x0,y0,moving));return true;
                }
                if let Some(to)=to{
                    if moving{move_pin(ctx,&path,to)}
                    else if ctx.state.sidebar_places[to].path==path{dispatch_hit_target(ctx,HitTarget::SidebarPlace(path),x,y);}
                }
            }
            ctx.state.pressed_pos=None;
            release=msg!=WM_CAPTURECHANGED;
            msg==WM_LBUTTONUP
        });
        unsafe{if capture{let _=SetCapture(hwnd);}if release{let _=ReleaseCapture();}}
        if handled||release{repaint(hwnd);}
        handled
    }

    const TIMER_ADDRESS_PROBE:usize=0x6D45;
    const ADDRESS_WAIT:&str="正在检查位置，按 Esc 取消";
    const TIMER_TEXT_STATUS:usize=0x6D44;
    const TIMER_ZIP_EDITS:usize=0x6D43;
    fn schedule_zip_check(hwnd:HWND){
        unsafe {let _=SetTimer(Some(hwnd),TIMER_ZIP_EDITS,650,None);}
    }
    fn zip_ready(ctx:&AppContext)->bool{
        ctx.state.active_popup==ActivePopup::None && ctx.state.input_focus==InputFocus::None
            && ctx.drag_start.is_none() && !ctx.state.conflict_dialog.open && ctx.guarded_action.is_none()
            && unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}==ctx.hwnd
    }
    fn show_transfer_reports(ctx: &mut AppContext) {
        let state = &mut ctx.state;
        if state.conflict_dialog.open || !state.conflicts.is_empty() { return; }
        if !state.transfer_history.available() {
            set_toast(ctx, "本窗口还没有已结束的传输或设备操作");
            return;
        }
        state.transfer_history.open(ctx.height);
        state.transfer_history.show(&mut state.conflict_dialog, 0);
        state.open_popup(ActivePopup::ConflictModal);
        if motion_timer_ms(state.motion_level).is_none() {
            state.conflict_dialog.anim.snap(1.);
        }
        kick_motion_timer(ctx.hwnd, state.motion_level);
    }

    fn show_next_conflict(ctx: &mut AppContext) {
        if ctx.guarded_action.is_some() || ctx.tag_edit.is_some() || ctx.batch_edit.is_some() || ctx.state.delete_pending.is_some() || ctx.state.delete_report.is_some() { return; }
        if let Some(next) = ctx.state.conflicts.front() {
            let name = &next.file_name;
            let folder = &next.folder;
            let compact = |s: &str| {
                let chars: Vec<_> = s.chars().collect();
                if chars.len() <= 24 { return s.to_owned() }
                format!("{}…{}", chars[..10].iter().collect::<String>(), chars[chars.len()-13..].iter().collect::<String>())
            };
            let message = format!("{}\n目标：{}", compact(name), compact(folder));
            use crate::state::ConflictKind;
            tracing::info!(job = next.job_id, kind = ?next.kind, "conflict_prompt");
            let dialog = &mut ctx.state.conflict_dialog;
            match next.kind {
                ConflictKind::WriteBlocked { code } => {
                    let (title, hint) = match code {
                        39 | 112 => ("目标磁盘空间不足", "请释放目标磁盘空间，然后重试。"),
                        32 | 33 => ("目标位置正被占用", "请关闭占用目标的程序，然后重试。"),
                        19 => ("目标磁盘写保护", "请确认磁盘可写后再重试。"),
                        _ => ("无法写入目标位置", "请确认有写入权限后再重试。"),
                    };
                    let drive = std::path::Path::new(folder).components().next()
                        .map(|c| c.as_os_str().to_string_lossy()).unwrap_or_default();
                    dialog.open_retry(title, &format!("{}  →  {}\n{}", compact(name), drive, hint));
                }
                ConflictKind::SourceBusy => dialog.open_retry(
                    "源文件正被占用",
                    &format!("{}\n请关闭正在使用它的程序，然后重试。", compact(name))),
                ConflictKind::Move { can_replace } => dialog.open_conflict(
                    if can_replace { "移动同名文件 · 替换时保留旧版" } else { "移动冲突 · 无法安全替换" },
                    &message, can_replace),
                ConflictKind::Copy { can_replace } => dialog.open_conflict("目标位置已有同名项目", &message, can_replace),
                ConflictKind::MoveMerge => dialog.open_directory_conflict(
                    &format!("{}\n移动后保留源目录，便于逐项撤销", compact(name))),
                ConflictKind::Merge => dialog.open_directory_conflict(&message),
                ConflictKind::Review { can_clean } => dialog.open_backup_review(&message, can_clean),
                ConflictKind::Cleanup => dialog.open_guarded("永久删除此旧版备份？", &message, "永久删除备份"),
            }
            if next.kind.batch_allowed() {
                dialog.enable_batch_choice(next.comparison.clone());
            }
            ctx.state.active_popup = ActivePopup::ConflictModal;
        } else {
            ctx.state.conflict_dialog.close();
            if ctx.state.active_popup == ActivePopup::ConflictModal {
                ctx.state.active_popup = ActivePopup::None;
            }
        }
        if motion_timer_ms(ctx.state.motion_level).is_none() {
            let target = if ctx.state.conflict_dialog.open { 1. } else { 0. };
            ctx.state.conflict_dialog.anim.snap(target);
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn conflict_input(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        if !matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK |
            WM_RBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_KEYDOWN | WM_KEYUP |
            WM_CHAR | WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_MOUSELEAVE | WM_CLOSE) {
            return false;
        }
        let mut capture = false;
        let mut release = false;
        let handled = APP.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else { return false };
            let Some(ctx) = guard.as_mut() else { return false };
            let reporting = ctx.state.transfer_history.active();
            let editing = ctx.tag_edit.is_some() || ctx.batch_edit.is_some();
            let dialog = &mut ctx.state.conflict_dialog;
            if !dialog.open {
                return false;
            }
            let vp = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
            let (x, y) = (lparam.0 as i16 as f32, (lparam.0 >> 16) as i16 as f32);
            let answer = match msg {
                WM_MOUSEWHEEL if reporting => {
                    let delta = (wparam.0 >> 16) as i16;
                    dialog.key(if delta > 0 { 0x21 } else { 0x22 }, false)
                }
                WM_KEYDOWN if reporting && wparam.0 == 0x43 && is_ctrl_down() => Some(luma_ui::DialogHit::Confirm),
                WM_MOUSEMOVE => {
                    ctx.state.hover_pos = (x,y);
                    dialog.pointer_move(vp, x, y);
                    None
                }
                WM_LBUTTONDOWN => {
                    if editing {
                        dialog.prompt_click(vp, x, y, is_shift_down(), |text, offset| ctx.renderer.hit_test_text_char(text, offset));
                    }
                    capture = dialog.press(vp, x, y);
                    None
                }
                WM_LBUTTONUP => {
                    release = true;
                    dialog.release(vp, x, y)
                }
                WM_CHAR if editing => {
                    if let Some(field) = dialog.prompt_input.as_mut() {
                        let unit = wparam.0 as u16;
                        if (0xD800..=0xDBFF).contains(&unit) {
                            ctx.pending_high_surrogate = Some(unit);
                        } else {
                            for ch in char::decode_utf16(ctx.pending_high_surrogate.take().into_iter().chain([unit])).flatten() {
                                field.insert_char(ch);
                            }
                        }
                    }
                    None
                }
                WM_KEYDOWN => {
                    let vk = wparam.0 as u32;
                    if editing && let Some(field) = dialog.prompt_input.as_mut() {
                        let shift = is_shift_down();
                        match vk {
                            8 => field.backspace(),
                            0x2E => field.delete_forward(),
                            0x25 => field.move_left(shift),
                            0x27 => field.move_right(shift),
                            0x24 => field.move_home(shift),
                            0x23 => field.move_end(shift),
                            0x41 if is_ctrl_down() => field.select_all(),
                            0x56 if is_ctrl_down() => {
                                if let Some(text) = read_text_from_clipboard(hwnd) { field.insert_str(&text); }
                            }
                            0x43 | 0x58 if is_ctrl_down() => {
                                if field.selection_range().is_some() && copy_text_to_clipboard(hwnd, &field.selected_text()) && vk == 0x58 {
                                    field.delete_selection();
                                }
                            }
                            _ => {}
                        }
                    }
                    dialog.key(vk, lparam.0 & (1 << 30) != 0)
                }
                WM_CLOSE => Some(luma_ui::DialogHit::Cancel),
                WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
                    dialog.cancel_pointer();
                    None
                }
                WM_MOUSELEAVE => {
                    dialog.leave();
                    None
                }
                _ => return true,
            };
            if ctx.guarded_action.is_some(){
                if let Some(choice)=answer{
                    if choice!=luma_ui::DialogHit::Confirm && matches!(ctx.guarded_action,Some(WorkerCmd::CommitZipEdit(_))){
                        set_toast(ctx,"副本已保留，可从“更多”重新检查 ZIP 编辑");
                    }
                    if let Some(cmd)=ctx.guarded_action.take() && choice==luma_ui::DialogHit::Confirm{
                        if matches!(cmd,WorkerCmd::CommitZipEdit(_)){ctx.zip_busy=true;}
                        let msg = match &cmd {
                            WorkerCmd::Portable{task,..} => {
                                start_device_progress(ctx.hwnd, task);
                                "正在核对设备项目，可从底栏取消删除"
                            }
                            WorkerCmd::CloudAction{task,..} => {
                                task.submit();
                                start_transfer_progress(ctx.hwnd);
                                "正在设置云文件夹及其内容，可从底栏取消"
                            }
                            _ => "正在更新 ZIP…",
                        };
                        ctx.engine.send(cmd);
                        set_toast(ctx,msg);
                    }
                    show_next_conflict(ctx);
                }
            }else if let Some(set)=&ctx.batch_edit {
                let text=dialog.prompt_input.as_ref().map(|f|f.text.as_str()).unwrap_or_default();
                dialog.message=set.preview(text);
                if let Some(hit)=answer{
                    if hit==luma_ui::DialogHit::Confirm{
                        if let Some(error)=(0..set.items.len()).find_map(|i|set.name(i,text).err()){
                            dialog.message=error;
                            release=true;
                            return true;
                        }
                        let base=text.to_owned();
                        if let Some(set)=ctx.batch_edit.take(){ctx.engine.send(WorkerCmd::RenameMany{set,base});}
                    }
                    ctx.batch_edit=None;
                    ctx.pending_high_surrogate=None;
                    show_next_conflict(ctx);
                }
            } else if let Some(choice) = answer && reporting {
                use luma_ui::DialogHit;
                match choice {
                    DialogHit::Confirm => {
                        let ok = copy_text_to_clipboard(hwnd, &ctx.state.transfer_history.text());
                        dialog.confirm_label = if ok { "已复制" } else { "复制失败" }.into();
                    }
                    DialogHit::ReportSelect => {
                        let (count, total) = ctx.state.select_unfinished_sources();
                        tracing::debug!(target:"luma_files::results", count, total, side=?ctx.state.current_tab().active_pane, "reselect_visible");
                        if count == 0 {
                            let msg = &mut ctx.state.conflict_dialog.message;
                            msg.truncate(msg.match_indices('\n').nth(1).map_or(msg.len(), |(i,_)| i));
                            msg.push_str("\n未找到可见源项，请打开源目录或检查筛选和折叠分组");
                        } else {
                            ctx.state.transfer_history.close();
                            ctx.state.conflict_dialog.close();
                            ctx.state.active_popup = ActivePopup::None;
                            ctx.state.input_focus = InputFocus::None;
                            let ti = ctx.state.active_tab_idx;
                            let side = ctx.state.current_tab().active_pane;
                            if let Some(path) = ctx.state.current_tab().active().primary_selected.clone() {
                                ensure_path_visible_in_pane(ctx, ti, side, &path);
                            }
                            trigger_preview_for_primary(ctx);
                            set_toast(ctx, format!("已选中 {count} / {total} 个未完成源项，请核对后操作"));
                            maybe_show_delete_report(ctx);
                        }
                    }
                    DialogHit::ReportFilter => ctx.state.transfer_history.toggle_filter(dialog),
                    DialogHit::Skip | DialogHit::Replace => {
                        ctx.state.transfer_history.show(dialog, if choice == DialogHit::Skip { -1 } else { 1 });
                    }
                    _ => {
                        ctx.state.transfer_history.close();
                        dialog.close();
                        ctx.state.active_popup = ActivePopup::None;
                        maybe_show_delete_report(ctx);
                    }
                }
            } else if let Some(choice) = answer && editing {
                finish_tag_prompt(ctx, choice);
            } else if let Some(choice) = answer && ctx.state.delete_pending.is_some() {
                finish_delete_confirm(ctx, choice);
            } else if answer.is_some() && ctx.state.delete_report.is_some() {
                ctx.state.delete_report = None;
                ctx.state.conflict_dialog.close();
                if ctx.state.active_popup == ActivePopup::ConflictModal {
                    ctx.state.active_popup = ActivePopup::None;
                }
                if ctx.state.conflicts.front().is_some() {
                    show_next_conflict(ctx);
                }
            } else if let Some(choice) = answer && let Some(prompt) = ctx.state.conflicts.pop_front() {
                let _ = prompt.send.send((choice, ctx.state.conflict_dialog.acknowledged()));
                show_next_conflict(ctx);
            }
            kick_motion_timer(hwnd, ctx.state.motion_level);
            true
        });
        if capture { unsafe { let _ = SetCapture(hwnd); } }
        if release { unsafe { let _ = ReleaseCapture(); } }
        if handled { repaint(hwnd); }
        handled
    }

    fn run_external_drag_out(
        hwnd: HWND,
        ext_src_pane: PaneId,
        ext_srcs: Vec<PathBuf>,
        cache_dirs: Vec<PathBuf>,
        category: &'static str,
    ) {
        let is_archive = category == "archive";
        let allow_move = !is_archive;
        let allow_link = !is_archive;
        let allowed_label = if is_archive { "copy" } else { "copy,move,link" };
        let ext_effect = crate::drag_effect(is_ctrl_down(), is_shift_down(), is_alt_down(), true);
        let (ext_copy, ext_lbl) =
            crate::format_drag_capsule_feedback_effect(ext_srcs.len(), ext_effect, None);
        set_ole_drag_capsule_guard(true, ext_src_pane, ext_srcs.clone());
        show_global_drag_capsule(&ext_lbl, ext_copy);
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE, 8, None);
        }
        let drag_out_started = Instant::now();
        let drag_out_count = ext_srcs.len();
        let locs: Vec<file_engine::shell::ShellLocation> = ext_srcs
            .into_iter()
            .map(file_engine::shell::ShellLocation::Path)
            .collect();
        let drop_source: IDropSource = LumaDropSource.into();
        let drag_res = file_engine::interop::start_drag(
            &locs,
            &drop_source,
            allow_move,
            allow_link,
        );
        let (drag_out_effect, drag_out_ok, drag_out_code) = match &drag_res {
            Ok(effect) => {
                let name = if effect.0 & 4 != 0 {
                    "link"
                } else if effect.0 & 2 != 0 {
                    "move"
                } else if effect.0 & 1 != 0 {
                    "copy"
                } else {
                    "none"
                };
                if is_archive {
                    if effect.0 == 1 {
                        (name, "true", "0")
                    } else if effect.0 == 0 {
                        (name, "false", "-4")
                    } else {
                        (name, "false", "-3")
                    }
                } else {
                    (name, "true", "0")
                }
            }
            Err(_) => ("none", "false", "-1"),
        };
        tracing::info!(
            "drag_out category={category} count={drag_out_count} allowed={allowed_label} effect={drag_out_effect} accepted={drag_out_ok} code={drag_out_code} elapsed_ms={}",
            drag_out_started.elapsed().as_millis() as u64
        );
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE);
        }
        set_ole_drag_capsule_guard(false, PaneId::Left, Vec::new());
        hide_global_drag_capsule_force(true);
        if !cache_dirs.is_empty() {
            if is_archive && drag_out_ok == "true" {
                for dir in &cache_dirs {
                    tracing::info!(
                        "archive_cache_keep reason=accepted_copy cache={}",
                        crate::engine_worker::archive_cache_label(dir)
                    );
                }
            } else {
                let reason = if is_archive && drag_out_effect != "none" {
                    "disallowed_effect"
                } else {
                    "cancel_or_none"
                };
                let mut cleaned = 0usize;
                let mut remaining = 0usize;
                for dir in &cache_dirs {
                    let (_, removed) =
                        crate::engine_worker::release_archive_cache_dir(dir, reason);
                    if removed {
                        cleaned += 1;
                    } else {
                        remaining += 1;
                    }
                }
                tracing::info!(
                    "drag_out_cache_cleanup category={category} count={} cleaned={cleaned} remaining={remaining} reason={reason}",
                    cache_dirs.len()
                );
            }
        }
        if let Ok(effect) = drag_res
            && (effect.0 & DROPEFFECT_MOVE.0) != 0
        {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                    let pane = ctx.state.current_tab().active_pane;
                    let p = ctx.state.current_tab().pane(pane).current_path.clone();
                    send_navigate(ctx, pane, p, None);
                }
            });
        }
        repaint(hwnd);
    }

    fn start_archive_drag_prep(
        ctx: &mut AppContext,
        pane: PaneId,
        srcs: &[PathBuf],
        archive_paths: Vec<String>,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let archive_set: std::collections::HashSet<String> = archive_paths.iter().cloned().collect();
        let plain: Vec<PathBuf> = srcs
            .iter()
            .filter(|p| !archive_set.contains(&p.to_string_lossy().into_owned()))
            .cloned()
            .collect();
        let source_count = srcs.len();
        std::thread::spawn(move || {
            let mut out: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
            for raw in &archive_paths {
                let Some((arch, inner)) = crate::state::parse_archive_virtual_path(raw) else {
                    continue;
                };
                if inner.is_empty() {
                    continue;
                }
                match crate::engine_worker::extract_archive_member_to_new_cache(
                    &arch,
                    &inner,
                    "drag",
                ) {
                    Ok((path, cache_dir)) => out.push((path, Some(cache_dir))),
                    Err(msg) => {
                        for (_, dir) in out.drain(..) {
                            if let Some(dir) = dir {
                                crate::engine_worker::release_archive_cache_dir(
                                    &dir,
                                    "prep_failed",
                                );
                            }
                        }
                        let _ = tx.send(Err(msg));
                        return;
                    }
                }
            }
            out.extend(plain.into_iter().map(|p| (p, None)));
            let _ = tx.send(Ok(out));
        });
        ctx.archive_drag = Some(ArchiveDragPrep {
            pane,
            source_count,
            started: Instant::now(),
            rx,
        });
        unsafe {
            let _ = SetTimer(Some(ctx.hwnd), TIMER_OLE_DRAG_CAPSULE, 8, None);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_GETOBJECT {
            let name=APP.with(|cell|{
                let guard=cell.try_borrow().ok()?;
                let ctx=guard.as_ref()?;
                let p=ctx.state.current_tab().active();
                let mut title=format!("Luma 文件管理器，{}，{} 个项目",p.display_title(),p.entries.len());
                if let Some(key)=&p.primary_selected {
                    if let Some(r)=p.entries.iter().find(|r|r.id==*key) {
                        title.push_str(&format!("，已选择 {}，{}，{}",r.name,r.file_type,r.size_display));
                    }
                    if p.selected_paths.len()>1 {title.push_str(&format!("，共选中 {} 项",p.selected_paths.len()));}
                }
                Some(title)
            });
            if let Some(result)=platform_win32::win32_impl::handle_wm_getobject(hwnd,wparam,lparam,platform_win32::UiaWindowRole::Files,name.as_deref()){return result;}
        }
        use luma_ui::touch::{self, Mode};
        let mode = touch::target_point(hwnd, msg, wparam).and_then(|((x, y), _)| {
            APP.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let ctx = guard.as_ref()?;
                let hit = ctx.renderer.hit_test(x as f32, y as f32);
                if !matches!(ctx.state.active_popup, ActivePopup::None) {
                    return Some(Mode::Target(touch::target_key(format!("{hit:?}"))));
                }
                Some(match hit {
                    Some(HitTarget::FileNameZone { pane, idx } | HitTarget::FileRow { pane, idx }) => {
                        let entry = ctx.state.current_tab().pane(pane).entries.get(idx)?;
                        Mode::FileCell(touch::target_key((&entry.full_path, pane == PaneId::Right)),pane==PaneId::Right)
                    }
                    Some(HitTarget::PaneBlank(side))=>Mode::FileSurface(side==PaneId::Right),
                    Some(HitTarget::FileCheckbox { pane, idx }) => {
                        let entry = ctx.state.current_tab().pane(pane).entries.get(idx)?;
                        Mode::Target(touch::target_key((&entry.full_path, pane == PaneId::Right)))
                    }
                    Some(HitTarget::ScrollbarTrack { .. } | HitTarget::SidebarScrollbarTrack { .. }
                        | HitTarget::ColDivider { .. } | HitTarget::ExtraColDivider { .. }) => Mode::Drag,
                    _ => Mode::ContextTarget(touch::target_key(format!("{hit:?}"))),
                })
            })
        }).unwrap_or(Mode::Scroll);
        if let Some(result) = touch::handle(hwnd, msg, wparam, lparam, mode) { return result; }
        if msg==windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE {
            crate::appearance::reload();
            repaint(hwnd);
        }
        if luma_ui::theme::colors_changed(msg) || (msg>=0xc000 && msg==wm_reload_theme_id()) {
            crate::appearance::reload();
            let transfer = TRANSFER_WIN_HWND.with(|slot| slot.get());
            if transfer != 0 {
                unsafe { let _ = InvalidateRect(Some(HWND(transfer as *mut std::ffi::c_void)), None, false); }
            }
            repaint(hwnd);
            return LRESULT(0);
        }
        use windows::Win32::UI::WindowsAndMessaging::{WM_IME_ENDCOMPOSITION, WM_KILLFOCUS};
        if matches!(msg, WM_IME_STARTCOMPOSITION_ID | WM_IME_ENDCOMPOSITION | WM_KILLFOCUS) {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                    ctx.ime_composing = msg == WM_IME_STARTCOMPOSITION_ID;
                    if msg == WM_KILLFOCUS && !ctx.state.ripples.ripples.is_empty() {
                        ctx.state.ripples.release_all();
                        kick_motion_timer(hwnd, ctx.state.motion_level);
                    }
                }
            });
        }
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_DPICHANGED {
            luma_ui::set_window_icons(hwnd);
        }
        if msg == WM_MOUSEMOVE {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut()
                    && !ctx.tracking_pointer {
                    ctx.tracking_pointer = track_pointer_leave(hwnd);
                }
            });
        } else if msg == WM_MOUSELEAVE {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                    ctx.tracking_pointer = false;
                    ctx.state.hover_pos = (-1., -1.);
                    if let Some(m) = ctx.state.open_with.as_mut() { m.chooser.leave(); }
                    ctx.state.hovered_tooltip = None;
                    ctx.state.hint_text.clear();
                    if ctx.state.floating_anchor().is_none()
                        && ctx.state.set_active_hover_key(None) {
                        kick_motion_timer(hwnd, ctx.state.motion_level);
                    }
                }
            });
            crate::shell_ext::cancel_hover_prewarm();
            unsafe { let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM); }
            repaint(hwnd);
        }
        if sheet_input(hwnd,msg,wparam,lparam) || reading_input(hwnd,msg,wparam,lparam) || media_input(hwnd,msg,wparam,lparam) || address_popup_input(hwnd,msg,wparam,lparam) || pin_input(hwnd,msg,lparam) || conflict_input(hwnd, msg, wparam, lparam) {
            return LRESULT(0);
        }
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
            WM_PRINT_FAILURE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        match wparam.0 as i32 {
                            2 => set_toast(ctx, "文件或命令已变化，请刷新后重新打开右键菜单"),
                            3 => set_toast(ctx, "系统菜单助手未正常返回，请重试或检查对应程序"),
                            -2147023673 => (),
                            code => set_toast(ctx, format!("命令调用失败（0x{code:08X}），请检查关联程序或重试")),
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_MENU_READY => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        finish_menu(ctx, wparam.0 as u64);
                        if ctx.state.floating_anchor().is_some() { sync_floating_ctx_menu(ctx); }
                    }
                });
                LRESULT(0)
            }
            crate::image_queue::WM_IMAGES_READY => {
                unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
                LRESULT(0)
            }
            WM_DEVICECHANGE => {
                crate::shell_ext::invalidate_live_context_menu_cache();
                if matches!(wparam.0, DBT_DEVNODES_CHANGED_ID | DBT_DEVICEARRIVAL_ID | DBT_DEVICEREMOVECOMPLETE_ID) {
                    unsafe { let _ = SetTimer(Some(hwnd), TIMER_VOLUMES, 180, None); }
                }
                LRESULT(1)
            }
            WM_SIZE => {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                let mut release_media=false;
                let mut borrowed = false;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(ctx) = guard.as_mut()
                    {
                        borrowed = true;
                        suggest_address(ctx,false);
                        if ctx.state.sync_directory_layout() && !ctx.state.extra_columns.is_empty() {
                            let tab=ctx.state.current_tab(); let p=tab.active();
                            if !p.entries.is_empty() {
                                ctx.engine.send(WorkerCmd::QueryExtraProperties { tab_id:tab.id, req_gen:p.active_request_id, pane:tab.active_pane,
                                    dir_path:PathBuf::from(&p.current_path),files:p.entries.iter().map(|r|r.full_path.clone()).collect(), columns:ctx.state.extra_columns.clone() });
                            }
                        }
                        if ctx.player.as_ref().is_some_and(|p| {
                            let tab=ctx.state.current_tab();
                            p.tab!=tab.id || p.pane!=tab.active_pane ||
                            tab.active().primary_selected.as_deref().map(std::path::Path::new)!=Some(p.path.as_path()) ||
                            !ctx.state.preview_open || ctx.state.details_mode
                        }){
                            ctx.player=None;
                        }
                        if ctx.player.is_none() && ctx.state.media.mode!=luma_ui::media_transport::Mode::Idle {
                            release_media=ctx.state.media.captured();
                            ctx.state.media=Default::default();
                        }
                        if ctx.state.active_popup == ActivePopup::None {
                            ctx.state.system_clipboard_has_files = advertises_files();
                        }
                        ctx.state.toolbar_width = ctx.width;
                        reflow_revealed_file(ctx);
                        ctx.renderer.render(&ctx.state, ctx.width, ctx.height);
                        if let Some(player)=&ctx.player {
                            // 独立菜单由系统叠放，保持视频表面不变。窗口内弹层才需要让出画面。
                            let floating = !ctx.ctx_menu_hwnd.0.is_null()
                                && ctx.state.floating_anchor().is_some();
                            let visible=(ctx.state.active_popup==ActivePopup::None || floating)
                                && !ctx.state.conflict_dialog.is_visible()
                                && ctx.renderer.transport_layout.is_some();
                            player.layout(visible.then_some(ctx.renderer.preview_box_rect));
                        }
                        schedule_visible_dir_sizes(ctx);
                        if ctx.renderer.has_deferred_icons && motion_timer_ms(ctx.state.motion_level).is_none() {
                            unsafe { let _ = SetTimer(Some(hwnd), TIMER_DEFERRED_ICONS, 24, None); }
                        }
                        if ctx.state.media.animating() || ctx.state.settings_scrollbar.borrow().is_animating() || ctx.state.preferences.borrow().active() || ctx.state.suggestions.flyout.borrow().is_animating() || ctx.state.ctx_menu_anim.active || ctx.renderer.has_active_thumb_fade || ctx.renderer.has_deferred_icons {
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if ctx.state.input_focus != InputFocus::None {
                            ime_pt = Some(ctx.renderer.active_caret_pos);
                        }
                    }
                });
                if release_media && unsafe{GetCapture()==hwnd}{unsafe{let _=ReleaseCapture();}}
                if !borrowed {
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
                        let _ = SetTimer(Some(hwnd), TIMER_DEFERRED_ICONS, 16, None);
                    }
                    return LRESULT(0);
                }
                if let Some((ix, iy)) = ime_pt {
                    update_ime_position(hwnd, ix, iy);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_STARTCOMPOSITION_ID | WM_IME_COMPOSITION_ID => {
                let ime_pt = APP.with(|cell| {
                    cell.try_borrow().ok().and_then(|g| g.as_ref().map(|ctx| {
                        let dialog = &ctx.state.conflict_dialog;
                        if (ctx.tag_edit.is_some() || ctx.batch_edit.is_some()) && dialog.prompt_input.is_some() {
                            let panel = dialog.panel_rect(luma_ui::RectF::new(0., 0., ctx.width, ctx.height));
                            let r = dialog.input_rect(panel);
                            (r.x + 10., r.y + r.h * 0.5)
                        } else { ctx.renderer.active_caret_pos }
                    }))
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        dismiss_menu_on_outside_press(ctx);
                        if let Some(HitTarget::Tab(i) | HitTarget::CloseTab(i)) = ctx.renderer.hit_test(x, y) {
                            dispatch_hit_target(ctx, HitTarget::CloseTab(i), 0., 0.);
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_TIMER => {
                let tid = wparam.0;
                if tid == TIMER_TRANSFER_PROGRESS {
                    APP.with(|cell| {
                        let Ok(mut guard) = cell.try_borrow_mut() else { return };
                        let Some(ctx) = guard.as_mut() else { return };
                        let cloud = ctx.state.cloud_task.visible();
                        let cloud_changed = cloud.as_ref().is_some_and(|t| t.changed());
                        let done = cloud.is_none() && ctx.state.device_task.active().is_none_or(|t| !t.submitted());
                        if done { unsafe { let _ = KillTimer(Some(hwnd), tid); } }
                        if ctx.state.device_task.changed() || cloud_changed || done {
                            if ctx.state.active_popup == ActivePopup::MoreMenu { sync_floating_ctx_menu(ctx); }
                            repaint(hwnd);
                        }
                    });
                    return LRESULT(0);
                }
                if tid==TIMER_ADDRESS_PROBE {
                    APP.with(|cell| {
                        let Ok(mut guard)=cell.try_borrow_mut() else {return};
                        let Some(ctx)=guard.as_mut() else {return};
                        let s=&mut ctx.state;
                        if let Some(job)=&mut s.address_pending {
                            let elapsed=job.started.elapsed();
                            if job.input==s.address_input.text && s.input_focus==InputFocus::AddressBar {
                                if !job.expired() {
                                    if !job.notified && elapsed.as_millis()>=700 {
                                        job.notified=true;
                                        set_toast(ctx,ADDRESS_WAIT);
                                    }
                                    return;
                                }
                                tracing::debug!(target:"luma_files::address",seq=job.seq,"位置检查超时");
                                s.invalidate_address_submit();
                                mark_address(ctx);
                                set_toast(ctx,"位置暂未响应，按 Enter 重试或 Esc 返回");
                            } else { s.invalidate_address_submit(); }
                        }
                        unsafe {let _=KillTimer(Some(hwnd),tid);}
                        if ctx.state.toast_message.as_deref()==Some(ADDRESS_WAIT) {
                            ctx.state.toast_message=None;
                            repaint(hwnd);
                        }
                    });
                    return LRESULT(0);
                }
                if tid==TIMER_TEXT_STATUS {
                    APP.with(|cell|{
                        let Ok(mut guard)=cell.try_borrow_mut() else{return};
                        let Some(ctx)=guard.as_mut() else{return};
                        if ctx.state.active_popup!=ActivePopup::SettingsModal || ctx.state.settings_tab!=crate::state::SettingsTab::Index {
                            unsafe {let _=KillTimer(Some(hwnd),tid);}
                            return;
                        }
                        if ctx.state.index_busy || ctx.state.text_busy || ctx.state.text_clear || ctx.state.text_poll.is_some() {return}
                        let serial=ctx.state.text_serial;
                        let sink=ctx.engine.event_handle();
                        if std::thread::Builder::new().name("files-text-status".into()).spawn(move||{
                            let mut info=crate::fulltext::snapshot();
                            use crate::index_daemon::*;
                            let volumes=match send_request(&DaemonRequest::Status,600) {
                                Ok(DaemonResponse::Status{volumes,pending_drives,text,..})=>{
                                    if let Some(t)=info.as_mut(){t.attach(text);}
                                    Some((volumes,pending_drives))
                                },
                                _=>None,
                            };
                            sink.send(WorkerEvent::TextSnapshot(serial,info,volumes,crate::index_storage::Storage::read()));
                        }).is_ok(){ctx.state.text_poll=Some(serial);}
                    });
                    return LRESULT(0);
                }
                if tid==TIMER_ZIP_EDITS{
                    unsafe {let _=KillTimer(Some(hwnd),tid);}
                    APP.with(|cell|{
                        if let Ok(mut guard)=cell.try_borrow_mut() && let Some(ctx)=guard.as_mut()
                            && !ctx.zip_busy && zip_ready(ctx) {
                            ctx.zip_busy=true;
                            ctx.engine.send(WorkerCmd::CheckZipEdits(false));
                        }
                    });
                    return LRESULT(0);
                }
                if tid == TIMER_TAB_DELIVERY {
                    poll_delivery(hwnd);
                    return LRESULT(0);
                }
                if tid == TIMER_DEFERRED_ICONS {
                    unsafe { let _ = KillTimer(Some(hwnd), tid); }
                    repaint(hwnd);
                    return LRESULT(0);
                }
                if tid == TIMER_VOLUMES {
                    unsafe { let _ = KillTimer(Some(hwnd), tid); }
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            refresh_volumes(ctx);
                        }
                    });
                    repaint(hwnd);
                    return LRESULT(0);
                }
                if tid == TIMER_TAGS {
                    let changed = APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut state| state.as_mut().map(poll_tags)).unwrap_or(false));
                    if changed { repaint(hwnd); }
                    return LRESULT(0);
                }
                if tid==TIMER_SELECT{
                    unsafe{let _=KillTimer(Some(hwnd),TIMER_SELECT);}
                    APP.with(|cell|{
                        let Ok(mut guard)=cell.try_borrow_mut()else{return};
                        let Some(ctx)=guard.as_mut()else{return};
                        if !ctx.state.hover_select||ctx.state.active_popup!=ActivePopup::None||ctx.state.input_focus!=InputFocus::None
                            ||ctx.drag_start.is_some()||is_ctrl_down()||is_shift_down()||unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}!=hwnd{return}
                        let (x,y)=ctx.state.hover_pos;
                        if let Some(HitTarget::FileRow{pane,idx}|HitTarget::FileNameZone{pane,idx})=ctx.renderer.hit_test(x,y)
                            && ctx.state.current_tab().pane(pane).selected_paths.len()<2{
                            dispatch_hit_target(ctx,HitTarget::FileRow{pane,idx},x,y);
                            repaint(hwnd);
                        }
                    });
                    return LRESULT(0);
                }
                if tid == TIMER_HOVER_PREWARM {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM);
                    }
                    if crate::shell_ext::fire_hover_prewarm_if_ready() {
                        unsafe { let _ = SetTimer(Some(hwnd), TIMER_HOVER_PREWARM, 10, None); }
                    }
                    return LRESULT(0);
                }
                if tid == TIMER_OLE_DRAG_CAPSULE {
                    update_ole_drag_capsule_live();
                    let mut finished: Option<(
                        PaneId,
                        usize,
                        Result<Vec<(PathBuf, Option<PathBuf>)>, String>,
                    )> = None;
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            let mut take = false;
                            if let Some(prep) = ctx.archive_drag.as_ref() {
                                match prep.rx.try_recv() {
                                    Ok(result) => {
                                        finished = Some((prep.pane, prep.source_count, result));
                                        take = true;
                                    }
                                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                        finished = Some((
                                            prep.pane,
                                            prep.source_count,
                                            Err("归档拖出准备线程中断".to_string()),
                                        ));
                                        take = true;
                                    }
                                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                                        if prep.started.elapsed().as_secs() > 30 {
                                            finished = Some((
                                                prep.pane,
                                                prep.source_count,
                                                Err("归档拖出准备超时".to_string()),
                                            ));
                                            take = true;
                                        }
                                    }
                                }
                            }
                            if take {
                                ctx.archive_drag = None;
                            }
                        }
                    });
                    if let Some((pane, count, result)) = finished {
                        match result {
                            Ok(items) if !items.is_empty() => {
                                let ldown = unsafe { GetKeyState(1) } < 0;
                                if ldown {
                                    tracing::info!(
                                        "drag_out_prep category=archive count={count} ok=true elapsed_ms=0"
                                    );
                                    let mut paths = Vec::with_capacity(items.len());
                                    let mut cache_dirs = Vec::new();
                                    for (path, dir) in items {
                                        paths.push(path);
                                        if let Some(dir) = dir {
                                            cache_dirs.push(dir);
                                        }
                                    }
                                    run_external_drag_out(
                                        hwnd,
                                        pane,
                                        paths,
                                        cache_dirs,
                                        "archive",
                                    );
                                } else {
                                    let mut cleaned = 0usize;
                                    let mut remaining = 0usize;
                                    let mut count_dirs = 0usize;
                                    for (_, dir) in items {
                                        if let Some(dir) = dir {
                                            count_dirs += 1;
                                            let (_, removed) =
                                                crate::engine_worker::release_archive_cache_dir(
                                                    &dir,
                                                    "drag_canceled",
                                                );
                                            if removed {
                                                cleaned += 1;
                                            } else {
                                                remaining += 1;
                                            }
                                        }
                                    }
                                    unsafe {
                                        let _ = KillTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE);
                                    }
                                    tracing::info!(
                                        "drag_out category=archive count={count} allowed=copy effect=none accepted=false code=-2 elapsed_ms=0"
                                    );
                                    tracing::info!(
                                        "drag_out_cache_cleanup category=archive count={count_dirs} cleaned={cleaned} remaining={remaining} reason=drag_canceled"
                                    );
                                }
                            }
                            Ok(items) => {
                                for (_, dir) in items {
                                    if let Some(dir) = dir {
                                        crate::engine_worker::release_archive_cache_dir(
                                            &dir,
                                            "empty_prep",
                                        );
                                    }
                                }
                                unsafe {
                                    let _ = KillTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE);
                                }
                            }
                            Err(message) => {
                                unsafe {
                                    let _ = KillTimer(Some(hwnd), TIMER_OLE_DRAG_CAPSULE);
                                }
                                tracing::info!(
                                    "drag_out_prep category=archive count={count} ok=false reason={message}"
                                );
                                APP.with(|cell| {
                                    if let Ok(mut guard) = cell.try_borrow_mut()
                                        && let Some(ctx) = guard.as_mut()
                                    {
                                        set_toast(ctx, format!("无法拖出归档项目：{message}"));
                                        repaint(hwnd);
                                    }
                                });
                            }
                        }
                    }
                    return LRESULT(0);
                }
                if tid == TIMER_LOADING_WATCHDOG {
                    let mut timed_out = 0usize;
                    let mut still_loading = false;
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            timed_out = ctx.state.sweep_loading_timeouts(
                                Instant::now(),
                                crate::state::PANE_LOADING_TIMEOUT,
                            );
                            still_loading = ctx.state.has_any_loading_pane();
                        }
                    });
                    if timed_out > 0 {
                        tracing::warn!(
                            "pane loading watchdog reset {} stuck pane(s) after {:?}",
                            timed_out,
                            crate::state::PANE_LOADING_TIMEOUT
                        );
                        repaint(hwnd);
                    }
                    if !still_loading {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_LOADING_WATCHDOG);
                        }
                    }
                    return LRESULT(0);
                }
                if tid == TIMER_SMOOTH_SCROLL {
                    let mut still_active = false;
                    let mut advanced = false;
                    let mut overlay_only = false;
                    let mut overlay_drawn = false;
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            advanced = true;
                            let ml = if motion_timer_ms(ctx.state.motion_level).is_none() { MotionLevel::Off } else { ctx.state.motion_level };
                            let dt = ctx.last_anim_tick.replace(Instant::now())
                                .map(|prev| prev.elapsed().as_secs_f32().clamp(0.004, 0.064))
                                .unwrap_or(0.016);
                            let tab = ctx.state.current_tab_mut();
                            let (nlv, left_scroll_act) = step_inertial_scroll(tab.left.scroll_y, tab.left.scroll_target_y, ml, dt);
                            tab.left.scroll_y = nlv;
                            let (nrv, right_scroll_act) = step_inertial_scroll(tab.right.scroll_y, tab.right.scroll_target_y, ml, dt);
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
                            let over_sb_sidebar = ctx.sidebar_scrollbar_drag.is_some()
                                || matches!(ctx.renderer.hit_test(hx, hy), Some(HitTarget::SidebarScrollbarTrack { .. }));
                            if !over_sb_sidebar && ctx.state.scrollbar_expand_sidebar.target > 0.01 {
                                ctx.state.scrollbar_expand_sidebar.animate_to(0.0, 140.0, false);
                                still_active = true;
                            }
                            let (npv, pact) = step_inertial_scroll(
                                ctx.state.preview_scroll_y,
                                ctx.state.preview_scroll_target_y,
                                ml, dt,
                            );
                            ctx.state.preview_scroll_y = npv;
                            if pact {
                                still_active = true;
                            }
                            if dt > 0.032 && ctx.floating_origin.is_some() {
                                tracing::debug!(target: "luma_files::menu", bounded_gap_ms = dt * 1000., "late_frame");
                            }
                            let dt = visual_frame_delta(dt);
                            let was_hint = !ctx.state.hint_anim.is_settled();
                            let bar_act = ctx.menu_pointer_dirty || ctx.floating_menu_bars.is_animating();
                            let was_animating = ctx.state.ctx_menu_anim.active;
                            let ctx_act = ctx.state.ctx_menu_anim.step(dt);
                            let was_closing = !ctx.state.submenu_anim.opening;
                            let sub_act = ctx.state.step_submenu(dt);
                            if was_closing && ctx.state.submenu_anim.opening {
                                ctx.floating_child_scroll = 0.;
                            }
                            let hint_act = ctx.state.hint_anim.step(dt);
                            if ctx.state.closing_ctx_menu && !ctx_act {
                                ctx.state.complete_ctx_menu_close();
                                sync_floating_ctx_menu(ctx);
                                overlay_drawn = true;
                            } else if was_animating || ctx_act || sub_act || bar_act {
                                overlay_only = !still_active && !was_hint && ctx.floating_origin.is_some();
                                sync_floating_ctx_menu(ctx);
                                overlay_drawn = true;
                                still_active = true;
                            }
                            if hint_act {
                                still_active = true;
                            }
                            if let Some(mut drag)=ctx.tab_drag && !drag.detached && ctx.state.drag_tab_idx.is_some() {
                                if advance_tab_drag(ctx,&mut drag,dt) { still_active=true; overlay_only=false; }
                                ctx.tab_drag=Some(drag);
                            }
                            if ctx.state.step_ui_anims(dt) || ctx.state.ripples.is_animating() || ctx.renderer.has_active_thumb_fade || ctx.renderer.has_deferred_icons {
                                overlay_only = false;
                                still_active = true;
                            }
                        }
                    });
                    if !advanced { return LRESULT(0); }
                    if !still_active {
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                                ctx.last_anim_tick = None;
                            }
                        });
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_SMOOTH_SCROLL);
                            MOTION_INTERVAL.set((0, 0));
                        }
                    }
                    // 菜单和列表同帧都有动画时，浮层只提交一次。
                    if !overlay_only {
                        if overlay_drawn { unsafe { let _ = InvalidateRect(Some(hwnd), None, false); } }
                        else { repaint(hwnd); }
                    }
                    return LRESULT(0);
                }
                unsafe {
                    let _ = KillTimer(Some(hwnd), tid);
                }
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        match tid {
                            TIMER_SPACE_HOLD => {
                                if ctx.space_down_at.is_some()
                                    && (ctx.state.active_popup != ActivePopup::QuickLookModal || ctx.state.closing_quicklook)
                                {
                                    ctx.space_hold_triggered = true;
                                    ctx.state.quick_look_hold_mode = true;
                                    ctx.state.open_popup(ActivePopup::QuickLookModal);
                                    refresh_registered_preview(ctx);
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
                            TIMER_SEARCH_DEBOUNCE => {
                                let Some((id, pane, generation)) = ctx.pending_search.take() else { return };
                                let tab = ctx.state.current_tab();
                                let p = tab.pane(pane);
                                if tab.id == id && p.active_request_id == generation
                                    && !p.content_pending && !p.search_query.trim().is_empty()
                                {
                                    send_search(ctx, pane, p.search_query.clone());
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        let events = ctx.engine.drain_events();
                        for ev in events {
                            match ev {
                                WorkerEvent::NetworkDrive { ch, targets, info } => {
                                    for target in targets {
                                        target.apply(&mut ctx.state, ch, &info);
                                    }
                                }
                                WorkerEvent::PlacesLoaded { generation, places, drives } => {
                                    ctx.state.sidebar_generation = generation;
                                    ctx.state.quick.known = places;
                                    ctx.state.rebuild_quick();
                                    ctx.state.sidebar_drives = drives;
                                }
                                WorkerEvent::DirSizeResolved {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    path,
                                    bytes,
                                    partial,
                                } => {
                                    if !ctx.state.recursive_folder_sizes { continue; }
                                    let target_tab_idx = if tab_id == 0 {
                                        Some(ctx.state.active_tab_idx)
                                    } else {
                                        ctx.state.tabs.iter().position(|t| t.id == tab_id)
                                    };
                                    if let Some(ti) = target_tab_idx {
                                        let p = ctx.state.tabs[ti].pane_mut(pane);
                                        if req_gen == 0 || p.active_request_id == req_gen {
                                            let target_idx = p.size_requests.remove(&path).filter(|&i| {
                                                p.entries.get(i).is_some_and(|r| r.is_dir && r.full_path == path)
                                            });
                                            if let Some(idx) = target_idx
                                                && let Some(row) = p.entries.get_mut(idx)
                                            {
                                                row.size_bytes = Some(bytes);
                                                row.size_display = if partial {
                                                    format!(">{}", format_bytes_adaptive(bytes))
                                                } else {
                                                    format_bytes_adaptive(bytes)
                                                };
                                            }
                                        }
                                    }
                                }
                                WorkerEvent::PropertySummaryReady(summary) => {
                                    if let Some(current) = &mut ctx.state.property_summary
                                        && std::sync::Arc::ptr_eq(&current.paths, &summary.paths)
                                    {
                                        *current = summary;
                                    }
                                }
                                WorkerEvent::Candidates(id,index,result)=>{
                                    if let Some(pm)=ctx.state.properties_modal.as_mut(){pm.sharing.accept_members(id,index,result);}
                                }
                                WorkerEvent::Shares(id,result)=>{
                                    if let Some(pm)=ctx.state.properties_modal.as_mut(){pm.sharing.accept(id,result);}
                                }
                                WorkerEvent::FolderStats { token, labels } => {
                                    if let Some(pm) = ctx.state.properties_modal.as_mut()
                                        && let Some(live) = &pm.scan_token
                                        && token.ptr_eq(&std::sync::Arc::downgrade(live))
                                    {
                                        pm.size_display = labels.0;
                                        pm.size_on_disk_display = labels.1;
                                        pm.child_summary = Some(labels.2);
                                    }
                                }
                                WorkerEvent::PropertiesAclLoaded { path, acl_lines, owner_name } => {
                                    if let Some(pm) = ctx.state.properties_modal.as_mut()
                                        && pm.path == path
                                    {
                                        pm.security_acl_lines = acl_lines;
                                        if let Some(ow) = owner_name {
                                            pm.owner_name = ow;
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
                                    error,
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
                                            let p = ctx.state.tabs[ti].pane_mut(pane);
                                            p.invalidate_layout();
                                            p.entries.extend(entries);
                                            p.finish_listing_page(done, error);
                                            if done {
                                                let mut merged = std::mem::take(&mut p.entries);
                                                p.active_template = detect_folder_template(&p.current_path, &merged);
                                                p.size_requests.clear();
                                                let p = ctx.state.tabs[ti].pane(pane);
                                                let downloads = ctx.state.template_for(&p.current_path, p.active_template) == FolderTemplate::Downloads;
                                                if downloads {
                                                    merged.sort_by_key(|r| std::cmp::Reverse(r.modified_epoch));
                                                } else {
                                                    ctx.state.sort_rows(&mut merged);
                                                }
                                                {
                                                    let pm = ctx.state.tabs[ti].pane_mut(pane);
                                                    pm.entries = merged;
                                                    pm.apply_property_sort();
                                                }
                                                let failed = ctx.state.tabs[ti].pane(pane).error_message.clone();
                                                finish_listing(ctx, ti, pane);
                                                if let Some(reason) = failed {
                                                    tracing::debug!(target:"luma_files::network", req_gen, ?pane, "后续页未完成");
                                                    if ti == ctx.state.active_tab_idx && pane == ctx.state.tabs[ti].active_pane {
                                                        set_toast(ctx, format!("目录未完整加载。{reason}"));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                WorkerEvent::ColumnCatalogLoaded { generation, columns } => {
                                    if generation == ctx.state.col_generation
                                        && matches!(ctx.state.active_popup, ActivePopup::ColumnChooserModal) {
                                        let mut chooser = crate::property_columns::catalog::chooser(
                                            ctx.state.col_chooser.selected.clone(), columns, false);
                                        chooser.cursor = ctx.state.col_chooser.cursor.take();
                                        ctx.state.col_chooser = chooser;
                                    }
                                }
                                WorkerEvent::ExtraPropertiesLoaded {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    values,mut keys,
                                } => {
                                    let target_tab_idx = if tab_id == 0 {
                                        Some(ctx.state.active_tab_idx)
                                    } else {
                                        ctx.state.tabs.iter().position(|t| t.id == tab_id)
                                    };
                                    if let Some(ti) = target_tab_idx {
                                        let p = ctx.state.tabs[ti].pane_mut(pane);
                                        if req_gen == 0 || p.active_request_id == req_gen {
                                            for (fp, prop_map) in values {
                                                let typed=p.property_keys.entry(fp.clone()).or_default();
                                                for name in prop_map.keys(){typed.remove(name);}
                                                if let Some(raw)=keys.remove(&fp){typed.extend(raw);}
                                                p.extra_props.entry(fp).or_default().extend(prop_map);
                                            }
                                            p.apply_property_sort();
                                        }
                                    }
                                }
                                WorkerEvent::TextSnapshot(serial,info,volumes,storage)=>{
                                    ctx.state.text_poll=None;
                                    if serial==ctx.state.text_serial && !ctx.state.text_busy && !ctx.state.text_clear
                                        && ctx.state.active_popup==ActivePopup::SettingsModal
                                        && ctx.state.settings_tab==crate::state::SettingsTab::Index
                                        && !ctx.state.index_busy {
                                        ctx.state.index_storage=Some(storage);
                                        ctx.state.index_info=volumes;
                                        if let Some(mut info)=info {
                                            info.skipped=ctx.state.text_info.skipped;
                                            ctx.state.text_info=info;
                                        }
                                    }
                                }
                                WorkerEvent::TextOverview{serial,done,result}=>{
                                    if serial==ctx.state.text_serial {
                                        ctx.state.text_busy=!done;
                                        match result{
                                            Ok(info)=>ctx.state.text_info=info,
                                            Err(e)=>set_toast(ctx,e),
                                        }
                                    }
                                }
                                WorkerEvent::ZipSaved(result)=>{
                                    ctx.zip_busy=false;
                                    match result{
                                        Ok(())=>{set_toast(ctx,"已写回 ZIP，原件可在替换备份中查看");schedule_zip_check(ctx.hwnd);}
                                        Err(e)=>set_toast(ctx,format!("{e} · 更多 → 打开 ZIP 编辑副本")),
                                    }
                                }
                                WorkerEvent::ZipPending(manual,result)=>{
                                    ctx.zip_busy=false;
                                    match result{
                                        Err(e)=>set_toast(ctx,e),
                                        Ok(list)=>{
                                            ctx.zip_dismissed.retain_mut(|old|{
                                                let Some(fresh)=list.iter().find(|item|item.same_copy_version(old)) else{return false};
                                                *old=fresh.clone();
                                                true
                                            });
                                            let next=list.iter().find(|e|!ctx.zip_dismissed.contains(e))
                                                .or_else(||if manual{ctx.zip_dismissed.first()}else{None}).cloned();
                                            if let Some(offer)=next{
                                                if zip_ready(ctx){
                                                    ctx.zip_dismissed.retain(|e|e!=&offer);
                                                    ctx.zip_dismissed.push(offer.clone());
                                                    ctx.state.open_popup(ActivePopup::ConflictModal);
                                                    ctx.state.conflict_dialog.open_guarded("将外部编辑写回压缩包？",
                                                        format!("{}\n写回会备份原包，取消会保留编辑副本。",offer.label()),"写回 ZIP");
                                                    ctx.guarded_action=Some(WorkerCmd::CommitZipEdit(offer));
                                                    if motion_timer_ms(ctx.state.motion_level).is_none(){ctx.state.conflict_dialog.anim.snap(1.);}
                                                    kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                                                    repaint(ctx.hwnd);
                                                }else if manual{set_toast(ctx,"请关闭其他弹窗后重试");}
                                            }else if manual{set_toast(ctx,"没有待写回的 ZIP 编辑");}
                                        }
                                    }
                                }
                                WorkerEvent::IndexOverview(info,storage)=>{
                                    ctx.state.index_busy=false;
                                    ctx.state.index_storage=Some(storage);
                                    ctx.state.index_info=info;
                                }
                                WorkerEvent::AddressChoices { query, paths } => {
                                    if !query.current(&ctx.state) || ctx.ime_composing || ctx.state.active_popup != ActivePopup::None {
                                        continue;
                                    }
                                    tracing::debug!(target:"luma_files::navigation", count=paths.len(), "address_candidates");
                                    if query.suggest {
                                        if query.dirs_only && paths.is_empty() { set_toast(ctx,"暂无可切换的子文件夹"); }
                                        ctx.state.suggestions.replace(paths);
                                        ctx.state.suggestions.sibling=query.dirs_only;
                                        repaint(hwnd);
                                    } else if let Some(text) = ctx.address_choices.replace(query.session, paths, query.reverse, false) {
                                        ctx.state.address_input.set_all(text, false);
                                    } else {
                                        set_toast(ctx, "未找到匹配的文件或目录");
                                    }
                                }
                                WorkerEvent::TreeChildren{key,request,result}=>{
                                    if ctx.state.pending_dirs.get(&key)!=Some(&request){continue}
                                    tracing::debug!(target:"luma_files::tree",request,ok=result.is_ok(),count=result.as_ref().map_or(0,Vec::len),"directory");
                                    match result{
                                        Ok(rows)=>{
                                            let empty=rows.is_empty();
                                            ctx.state.finish_sidebar_dir(key,request,rows);
                                            if empty {set_toast(ctx,"没有可展开的子文件夹");}
                                            kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                                        }
                                        Err(message)=>{
                                            ctx.state.pending_dirs.remove(&key);
                                            set_toast(ctx,&format!("无法展开文件夹 · {message}"));
                                        }
                                    }
                                }
                                WorkerEvent::SidebarBranch { tab_id, pane, path, tree } => {
                                    let t = ctx.state.current_tab();
                                    if t.id == tab_id && t.active_pane == pane && t.active().current_path == path {
                                        apply_navigation_branch(ctx, &path, tree);
                                    }
                                }
                                WorkerEvent::FolderCreated { tab_id, pane, parent_dir, result } => {
                                    let t = ctx.state.current_tab();
                                    match result {
                                        Ok(path) if t.id == tab_id && t.active_pane == pane
                                            && PathBuf::from(&t.active().current_path) == parent_dir => {
                                            let selected = path.to_string_lossy().into_owned();
                                            let parent = t.active().current_path.clone();
                                            send_navigate(ctx, pane, parent, Some(selected.clone()));
                                            ctx.state.current_tab_mut().active_mut().rename_created_folder = Some(selected);
                                        }
                                        Ok(_) => set_toast(ctx, "已在原目录新建文件夹"),
                                        Err(msg) => set_toast(ctx, format!("新建文件夹失败 · {msg}")),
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
                                    done,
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
                                    if done && entries.is_empty() && let Some(reason) = &error
                                        && ctx.state.tabs[ti].pane_mut(pane).retain_on_refresh_error(&path, reason)
                                    {
                                        tracing::debug!(target:"luma_files::network", req_gen, ?pane, "刷新失败，保留原列表");
                                        if ti == ctx.state.active_tab_idx && pane == ctx.state.tabs[ti].active_pane {
                                            set_toast(ctx, format!("刷新失败，保留上次内容。{reason}"));
                                        }
                                        continue;
                                    }
                                    let path=if done && error.is_none() && let Some(page)=crate::state::gallery_page(&path)
                                        && page>=ctx.state.tabs[ti].pane(pane).gallery.pages() {
                                        let last=ctx.state.tabs[ti].pane(pane).gallery.pages()-1;
                                        crate::state::gallery_path(last,crate::state::gallery_month(&path))
                                    } else {path};
                                    let is_active_tab = ti == ctx.state.active_tab_idx;
                                    for row in &mut entries {
                                        let key = normalize_path_key(&row.full_path.to_string_lossy());
                                        row.tag = ctx.state.tags.get(&key).copied();
                                    }
                                    let detected_tpl = detect_folder_template(&path, &entries);
                                    let template = ctx.state.template_for(&path, detected_tpl);
                                    if template == FolderTemplate::Downloads && crate::state::gallery_page(&path).is_none() {
                                        entries.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch));
                                    } else if path != "shell:ThisPc" && !path.eq_ignore_ascii_case("shell:Home") && crate::state::gallery_page(&path).is_none() {
                                        ctx.state.sort_rows(&mut entries);
                                    }
                                    tracing::debug!(target: "luma_files::template", ?template, count=entries.len(), "目录模板");
                                    let active = is_active_tab && ctx.state.tabs[ti].active_pane == pane;
                                    let p = ctx.state.tabs[ti].pane_mut(pane);
                                    let changed = p.pending_navigation || normalize_path_key(&p.current_path) != normalize_path_key(&path);
                                    let keep_order=(!changed).then(||p.property_sort.take()).flatten();
                                    p.pending_navigation = false;
                                    p.reset_content();
                                    p.property_sort=keep_order;
                                    p.pending_select = select_file;
                                    p.gallery_more = crate::state::gallery_page(&path).is_some() && entries.len()>crate::state::GALLERY_LIMIT;
                                    if p.gallery_more { entries.truncate(crate::state::GALLERY_LIMIT); }
                                    p.current_path = path;
                                    p.entries = entries;
                                    p.apply_property_sort();
                                    p.finish_listing_page(done, error);
                                    p.active_template = detected_tpl;
                                    if changed {
                                        p.scroll_y = 0.0;
                                        p.scroll_target_y = 0.0;
                                        p.clear_selection();
                                        p.selection_anchor = None;
                                        if active {
                                            ctx.state.breadcrumb_scroll_x = f32::INFINITY;
                                            if let Some((dir, is_this_pc)) = ctx.state.pending_nav_anim.take() {
                                                ctx.state.trigger_nav_anim(dir, is_this_pc);
                                                ctx.last_anim_tick = Some(Instant::now());
                                                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                            }
                                        }
                                    }
                                    if done {
                                        finish_listing(ctx, ti, pane);
                                    }
                                }
                                WorkerEvent::SearchFinished {tab_id,pane,req_gen} => {
                                    if let Some(ti)=ctx.state.tabs.iter().position(|t|t.id==tab_id && t.pane(pane).active_request_id==req_gen && t.pane(pane).handoff.is_some()) {
                                        restore_delivery(ctx,ti,pane);
                                        if ti==ctx.state.active_tab_idx && pane==ctx.state.current_tab().active_pane {sync_preview_for_active_tab(ctx);}
                                    }
                                }
                                WorkerEvent::SearchStatus { tab_id, pane, req_gen, message, more } => {
                                    if let Some(tab) = ctx.state.tabs.iter_mut().find(|t| t.id == tab_id) {
                                        let p = tab.pane_mut(pane);
                                        if p.active_request_id == req_gen && p.search_active {
                                            p.search_status = message;
                                            p.search_more = more;
                                            if more && let Some((generation,snapshot))=&p.handoff && *generation==req_gen {
                                                if snapshot.loaded>p.entries.len() {
                                                    tracing::debug!(target:"luma_files::handoff",?pane,rows=p.entries.len(),loaded=snapshot.loaded,"resume next page");
                                                    p.search_more=false;
                                                    ctx.engine.send(WorkerCmd::SearchMore{tab_id,pane,req_gen});
                                                } else if let Some(ti)=ctx.state.tabs.iter().position(|t|t.id==tab_id) {
                                                    restore_delivery(ctx,ti,pane);
                                                    if ti==ctx.state.active_tab_idx && pane==ctx.state.current_tab().active_pane {sync_preview_for_active_tab(ctx);}
                                                }
                                            }
                                        }
                                    }
                                }
                                WorkerEvent::SearchResults {
                                    tab_id,
                                    req_gen,
                                    pane,
                                    mut entries,
                                    warming_hint,
                                    append,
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
                                        if !p.structured_search {
                                            p.search_status = if entries.len() >= 250 {
                                                "前 250 项 · Ctrl+Enter 深入搜索".into()
                                            } else { String::new() };
                                        }
                                        p.apply_search_rows(entries, append);
                                    }
                                    if !ctx.state.tabs[ti].pane(pane).structured_search {
                                        restore_delivery(ctx,ti,pane);
                                    }
                                    let active = ti == ctx.state.active_tab_idx && pane == ctx.state.current_tab().active_pane;
                                    // 追加不会移除既有行。不要重置正在阅读的页、缩放和播放状态。
                                    if !append {
                                        let _ = prune_selection_to_visible(ctx, ti, pane);
                                        if active { sync_preview_for_active_tab(ctx); }
                                    } else if active {
                                        tracing::debug!(target:"luma_files::query",rows=ctx.state.current_tab().active().entries.len(),
                                            preview=ctx.state.preview_gen,"append without preview reset");
                                    }
                                }
                                WorkerEvent::OpenWithReady(mut modal) => {
                                    modal.chooser.grid = ctx.state.open_with_grid;
                                    tracing::debug!(target:"luma_files::open_with", count=modal.candidates.len(), grid=modal.chooser.grid, "应用列表就绪");
                                    ctx.state.open_with = Some(modal);
                                    ctx.state.clear_input_focus();
                                    ctx.state.open_popup(ActivePopup::OpenWithModal);
                                    ctx.state.trigger_modal_open(ctx.width * 0.5, ctx.height * 0.5);
                                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                    sync_floating_ctx_menu(ctx);
                                }
                                WorkerEvent::OpenWithIcon { row_id, icon } => {
                                    if let Some(m) = ctx.state.open_with.as_mut()
                                        && let Some(row) = m.candidates.iter_mut().find(|row| row.row_id == row_id)
                                        && row.icon.is_none() {
                                        row.icon = Some(icon);
                                    }
                                }
                                WorkerEvent::OpenWithMore { path, rows, done } => {
                                    if ctx.state.active_popup == ActivePopup::OpenWithModal
                                        && let Some(m) = ctx.state.open_with.as_mut()
                                        && m.file_path == path && m.chooser.loading {
                                        let mut seen: std::collections::HashSet<_> = m.candidates.iter().map(|r| r.row_id).collect();
                                        m.candidates.extend(rows.into_iter().filter(|r| seen.insert(r.row_id)));
                                        m.chooser.loading = !done;
                                        m.chooser.more_loaded = done;
                                        if m.with_rows(|c, rows| c.current(rows).is_none()) {
                                            let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                                            m.with_rows(|c, rows| c.reset_results(bounds, rows));
                                        }
                                        tracing::debug!(target:"luma_files::open_with", count=m.candidates.len(), done, "更多应用");
                                    }
                                }
                                WorkerEvent::OpenWithPicked { path, row } => {
                                    if ctx.state.active_popup == ActivePopup::OpenWithModal
                                        && let Some(m) = ctx.state.open_with.as_mut()
                                        && m.file_path == path && m.chooser.picking {
                                        m.select_picked(row, luma_ui::RectF::new(0., 0., ctx.width, ctx.height));
                                    }
                                }
                                WorkerEvent::OpenWithCancelled => {
                                    if let Some(m) = ctx.state.open_with.as_mut() { m.chooser.picking = false; }
                                }
                                WorkerEvent::OpenWithStale => {
                                    if let Some(m) = ctx.state.open_with.as_mut() {
                                        m.stale_token = true;
                                        m.chooser.picking = false;
                                        m.chooser.loading = false;
                                    }
                                    if ctx.state.active_popup != ActivePopup::OpenWithModal {
                                        set_toast(ctx, "打开方式列表已过期，请重新选择");
                                    }
                                }
                                WorkerEvent::LocalExeFeedback(msg) => {
                                    if let Some(m) = ctx.state.open_with.as_mut() {
                                        if m.chooser.picking { m.chooser.picking = false; }
                                        else { m.chooser.loading = false; }
                                        m.chooser.message = Some(msg.clone());
                                        m.local_exe_status = Some(msg);
                                    }
                                }
                                WorkerEvent::GalleryChanged=>{
                                    if ctx.state.active_popup==ActivePopup::None && ctx.state.rename_target_path.is_none() {
                                        let mut paths=std::collections::HashSet::new();
                                        for tab in &ctx.state.tabs {
                                            for side in [PaneId::Left,PaneId::Right] {
                                                if side==PaneId::Right && !tab.dual_pane {continue}
                                                let p=tab.pane(side);
                                                if !p.pending_navigation && !p.loading && !p.search_active && p.handoff.is_none()
                                                    && crate::state::gallery_page(&p.current_path).is_some(){
                                                    paths.insert(p.current_path.clone());
                                                }
                                            }
                                        }
                                        for path in paths {refresh_panes_at_dir(ctx,std::path::Path::new(&path));}
                                    }
                                }
                                WorkerEvent::GalleryMonths{tab_id,pane,req_gen,months}=>{
                                    if let Some(tab)=ctx.state.tabs.iter_mut().find(|t|t.id==tab_id){
                                        let p=tab.pane_mut(pane);
                                        if p.active_request_id==req_gen {p.gallery=months;}
                                    }
                                }
                                WorkerEvent::PlaybackProgress{id,paused,position,duration}=>{
                                    if ctx.player.as_ref().is_some_and(|p|p.id==id){
                                        ctx.state.media.progress(paused,position,duration);
                                        repaint(hwnd);
                                    }
                                }
                                WorkerEvent::PlaybackEnd{id,failed}=>{
                                    if ctx.player.as_ref().is_some_and(|p|p.id==id){
                                        ctx.player=None;
                                        if failed{set_toast(ctx,"系统解码器无法播放此文件，可选择打开方式");}
                                        repaint(hwnd);
                                    }
                                }
                                WorkerEvent::PreviewReady { req_gen, preview } => {
                                    if req_gen == ctx.state.preview_gen {
                                        if let PreviewContentUi::Folder{folder_count,file_count,partial,..}=&preview {
                                            tracing::debug!(target:"luma_files::history",req_gen,folder_count,file_count,partial,"folder preview");
                                        }
                                        if let PreviewContentUi::Image { pdf_page, pdf_page_count: Some(_), .. } = &ctx.state.preview
                                            && !matches!(preview, PreviewContentUi::Image { pdf_page_count: Some(_), .. })
                                        {
                                            ctx.state.preview_pdf_page = *pdf_page;
                                            set_toast(ctx, "无法读取目标页，已保留当前页");
                                            continue;
                                        }
                                        let switching=ctx.state.sheet_cursor.pending.is_some();
                                        if switching && !matches!(preview,PreviewContentUi::Table{..}){
                                            ctx.state.sheet_cursor.pending=None;
                                            set_toast(ctx,"无法切换工作表，已保留当前内容");
                                            continue;
                                        }
                                        if let PreviewContentUi::Table{sheet_index,sheet_count,rows,truncated,..}=&preview{
                                            tracing::debug!(target:"luma_files::workbook",page=*sheet_index,count=*sheet_count,rows=rows.height(),cols=rows.width(),truncated,"工作表就绪");
                                            ctx.state.reset_preview_view();
                                        }
                                        if let (PreviewContentUi::Image {pdf_page:from,pdf_page_count:Some(_),..},
                                                PreviewContentUi::Image {pdf_page:to,pdf_page_count:Some(_),..}) = (&ctx.state.preview,&preview) {
                                            tracing::debug!(target:"luma_files::pages",req_gen,from=*from,to=*to,"切换预览页");
                                            if from!=to {ctx.state.page_view.get_mut().page_changed();}
                                            for pager in &mut ctx.state.document_pagers[..2] {
                                                pager.get_mut().arrive(*from,*to,ctx.state.motion_level as u8);
                                            }
                                            kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                                        }
                                        ctx.renderer.invalidate_preview_bitmap();
                                        ctx.state.preview = preview;
                                        refresh_registered_preview(ctx);
                                    }
                                }
                                WorkerEvent::RegisteredPreview { req_gen, preview } => {
                                    if req_gen == ctx.state.preview_gen && preview_visible(&ctx.state)
                                        && !matches!(ctx.state.preview,PreviewContentUi::Image{pdf_page_count:Some(_),..})
                                        && ctx.state.preview_sel_anchor.is_none()
                                    {
                                        ctx.renderer.invalidate_preview_bitmap();
                                        ctx.state.registered_preview = Some(preview);
                                        if !matches!(ctx.state.preview,PreviewContentUi::Table{..}){ctx.state.reset_preview_view();}
                                    }
                                }
                                WorkerEvent::BatchProgress(bp) => {
                                    let done_flag = bp.finished;
                                    let had_err = bp.failed_reason.is_some();
                                    if !ctx.state.conflict_dialog.open {
                                        sync_transfer_progress_window(&bp);
                                    }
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
                                WorkerEvent::RenameReady(set)=>{
                                    let tab=ctx.state.current_tab();
                                    if set.items.len()<2 || tab.id!=set.tab || tab.active_pane!=set.pane
                                        || ctx.state.conflict_dialog.open || ctx.state.selection_for_action(tab.active()).iter().ne(set.items.iter().map(|(p,_)|p)) {continue;}
                                    let first=&set.items[0];
                                    let name=if first.1.is_dir{first.0.file_name()}else{first.0.file_stem()}.unwrap_or_default().to_string_lossy();
                                    let dialog=&mut ctx.state.conflict_dialog;
                                    dialog.open_prompt(format!("批量重命名 · {} 项",set.items.len()),set.preview(&name),"输入名称，自动编号并保留扩展名",name,"重命名");
                                    dialog.enable_prompt_editing();
                                    if motion_timer_ms(ctx.state.motion_level).is_none(){dialog.anim.snap(1.);}
                                    ctx.batch_edit=Some(set);
                                    ctx.pending_high_surrogate=None;
                                    ctx.state.clear_input_focus();
                                    ctx.state.open_popup(ActivePopup::ConflictModal);
                                    kick_motion_timer(hwnd,ctx.state.motion_level);
                                }
                                WorkerEvent::TransferReport(report) => ctx.state.transfer_history.push(report),
                                WorkerEvent::Conflict(prompt) => {
                                    if ctx.state.transfer_history.active() {
                                        ctx.state.transfer_history.close();
                                        ctx.state.conflict_dialog.close();
                                    }
                                    let first = ctx.state.conflicts.is_empty();
                                    ctx.state.conflicts.push_back(prompt);
                                    if first {
                                        cancel_all_pointer_drags(ctx);
                                        let progress = TRANSFER_WIN_HWND.with(|slot| slot.get());
                                        if progress != 0 {
                                            unsafe { let _ = ShowWindow(HWND(progress as _), SW_HIDE); }
                                        }
                                        cancel_menu_request(ctx);
                                        ctx.state.closing_ctx_menu = false;
                                        ctx.state.active_popup = ActivePopup::None;
                                        sync_floating_ctx_menu(ctx);
                                        if ctx.state.main_hidden_for_transfer {
                                            ctx.state.main_hidden_for_transfer = false;
                                            unsafe { let _ = ShowWindow(ctx.hwnd, SW_RESTORE); }
                                        }
                                        show_next_conflict(ctx);
                                    }
                                }
                                WorkerEvent::DropConflict(id) => {
                                    let current = ctx.state.conflicts.front().is_some_and(|q| q.job_id == id);
                                    ctx.state.conflicts.retain(|q| q.job_id != id);
                                    if current { show_next_conflict(ctx); }
                                }
                                WorkerEvent::Toast(t) => {
                                    set_toast(ctx, t);
                                }
                                WorkerEvent::DeleteConfirmReady { tab_id, pane, seq, targets, missing, in_recycle } => {
                                    let prepared = ctx.state.delete_prepare.clone().filter(|p| {
                                        p.tab_id == tab_id && p.pane == pane && p.seq == seq
                                    });
                                    let Some(prep) = prepared else {
                                        tracing::info!("delete_confirm stale seq={seq} stage=prepare");
                                        continue;
                                    };
                                    let still_current = ctx.state.delete_confirm_seq == seq && {
                                        let tab = ctx.state.current_tab();
                                        tab.id == tab_id
                                            && tab.active_pane == pane
                                            && tab.pane(pane).current_path == prep.path
                                    };
                                    ctx.state.delete_prepare = None;
                                    if !still_current {
                                        tracing::info!("delete_confirm stale seq={seq} stage=view");
                                        continue;
                                    }
                                    if targets.is_empty() {
                                        let reason = missing
                                            .first()
                                            .map(|(_, r)| r.clone())
                                            .unwrap_or_else(|| "目标已不存在".to_string());
                                        tracing::info!("delete_confirm empty seq={seq} missing={}", missing.len());
                                        set_toast(ctx, format!("没有可永久删除的项目：{reason}"));
                                        continue;
                                    }
                                    let missing_count = missing.len();
                                    ctx.state.delete_pending = Some(crate::state::DeletePending {
                                        tab_id,
                                        pane,
                                        path: prep.path,
                                        seq,
                                        targets: targets.clone(),
                                        in_recycle,
                                    });
                                    open_delete_confirm_dialog(ctx, seq, &targets, missing_count, in_recycle);
                                }
                                WorkerEvent::DeleteFailures { request, permanent, total, failures } => {
                                    tracing::info!(
                                        "delete_confirm result seq={request} permanent={permanent} total={total} failed={} codes={:?}",
                                        failures.len(),
                                        failures.iter().map(|f| f.code).collect::<Vec<_>>()
                                    );
                                    if !failures.is_empty() {
                                        ctx.state.delete_report = Some(DeleteReport { permanent, total, failures });
                                        maybe_show_delete_report(ctx);
                                    }
                                }
                                WorkerEvent::VirtualImportDone { request, dest_dir, report } => {
                                    refresh_panes_at_dir(ctx, &dest_dir);
                                    tracing::info!(
                                        "virtual_import_done request={request} created={} failed={} renamed={} bytes={} elapsed_ms={}",
                                        report.created,
                                        report.failed,
                                        report.renamed,
                                        report.bytes,
                                        report.elapsed_ms
                                    );
                                    if report.failed == 0 {
                                        set_toast(
                                            ctx,
                                            format!(
                                                "已导入 {} 个项目（{}）",
                                                report.created,
                                                format_bytes_adaptive(report.bytes)
                                            ),
                                        );
                                    } else {
                                        let stages: Vec<String> = report
                                            .failures
                                            .iter()
                                            .take(3)
                                            .map(|f| format!("第{}项 {} 错误 {}", f.index + 1, f.stage, f.code))
                                            .collect();
                                        set_toast(
                                            ctx,
                                            format!(
                                                "已导入 {} 项，{} 项失败：{}",
                                                report.created,
                                                report.failed,
                                                stages.join("；")
                                            ),
                                        );
                                    }
                                }
                                WorkerEvent::ShortcutsCreated { request: _, category: _, created, failed, elapsed_ms: _ } => {
                                    if failed.is_empty() {
                                        if created > 0 {
                                            set_toast(ctx, format!("已创建 {created} 个快捷方式"));
                                        }
                                    } else {
                                        let detail = failed.iter().take(3)
                                            .map(|(name, reason, _)| format!("{name}：{reason}"))
                                            .collect::<Vec<_>>()
                                            .join("；");
                                        let more = if failed.len() > 3 {
                                            format!(" 等 {} 项", failed.len())
                                        } else {
                                            String::new()
                                        };
                                        set_toast(
                                            ctx,
                                            format!("已创建 {created} 个快捷方式，{} 个失败：{detail}{more}", failed.len()),
                                        );
                                    }
                                }
                                WorkerEvent::AddressResolved { tab_id, pane, seq, outcome } => {
                                    let probe = std::env::var_os("LUMA_LOCATION_PROBE").is_some();
                                    let Some(request_id) = ctx.state.address_pending.as_ref().filter(|p| {
                                        p.tab_id == tab_id && p.pane == pane && p.seq == seq
                                    }).map(|p| p.request_id) else {
                                        if probe { tracing::info!("location_probe address_stale stage=pending"); }
                                        continue;
                                    };
                                    let still_current = {
                                        let tab = ctx.state.current_tab();
                                        tab.id == tab_id
                                            && tab.active_pane == pane
                                            && tab.pane(pane).active_request_id == request_id
                                            && ctx.state.editing_address()
                                            && ctx.state.address_pending.as_ref().is_some_and(|job| job.input==ctx.state.address_input.text)
                                    };
                                    let timed_out=ctx.state.address_pending.take().is_some_and(|job|job.expired());
                                    unsafe {let _=KillTimer(Some(hwnd),TIMER_ADDRESS_PROBE);}
                                    if ctx.state.toast_message.as_deref()==Some(ADDRESS_WAIT) {ctx.state.toast_message=None;}
                                    if still_current && timed_out {
                                        set_toast(ctx,"位置暂未响应，按 Enter 重试或 Esc 返回");
                                        continue;
                                    }
                                    if !still_current {
                                        if probe { tracing::info!("location_probe address_stale stage=view"); }
                                        continue;
                                    }
                                    if matches!(outcome, AddressOutcome::Navigate(_) | AddressOutcome::Open(_)) {
                                        ctx.state.clear_input_focus();
                                    }
                                    match outcome {
                                        AddressOutcome::Failed(reason) => {
                                            ctx.state.trigger_addr_shake();
                                            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                            set_toast(ctx,reason);
                                        }
                                        AddressOutcome::Navigate(path) => {
                                            if probe { tracing::info!("location_probe address_apply action=navigate target={path}"); }
                                            ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                                            on_navigated(ctx);
                                            send_navigate(ctx, pane, path, None);
                                        }
                                        AddressOutcome::Open(path) => {
                                            if probe { tracing::info!("location_probe address_apply action=open target={}", path.to_string_lossy()); }
                                            ctx.engine.send(WorkerCmd::OpenDefault { path });
                                        }
                                        AddressOutcome::Missing(raw) => {
                                            if probe { tracing::info!("location_probe address_apply action=missing target={raw}"); }
                                            ctx.state.trigger_addr_shake();
                                            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                                            set_toast(ctx, format!("路径不存在：{raw}"));
                                        }
                                    }
                                }
                                WorkerEvent::CloudFolderReady { tab, pane, path, task } => {
                                    let current = ctx.state.current_tab();
                                    if task.cancelled() || tab != current.id || pane != current.active_pane
                                        || selected_path_list(ctx) != [path.clone()] || ctx.guarded_action.is_some()
                                        || ctx.state.conflict_dialog.open
                                        || (ctx.state.active_popup != ActivePopup::None && !ctx.state.closing_ctx_menu)
                                    {
                                        set_toast(ctx, "操作已取消，未更改云文件夹");
                                        continue;
                                    }
                                    let keep = task.action == crate::cloud::Action::KeepTree;
                                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                                    let impact = if keep { "可能下载大量文件并占用本机空间。" }
                                        else { "释放空间后，离线时可能无法打开文件。" };
                                    let message = format!("文件夹  {name}\n设置会应用到此文件夹及全部子项。\n{impact}\n中途取消不会撤销已生效的设置。");
                                    let label = if keep { "确认保留" } else { "应用设置" };
                                    ctx.state.clear_input_focus();
                                    ctx.state.open_popup(ActivePopup::ConflictModal);
                                    ctx.state.conflict_dialog.open_guarded(task.action.label(), message, label);
                                    ctx.state.conflict_dialog.tone = luma_ui::DialogTone::Warning;
                                    ctx.guarded_action = Some(WorkerCmd::CloudAction { task, paths: vec![path] });
                                    if motion_timer_ms(ctx.state.motion_level).is_none() { ctx.state.conflict_dialog.anim.snap(1.); }
                                    kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                                    repaint(ctx.hwnd);
                                }
                                WorkerEvent::CloudChanged(updates) => {
                                    let changed = ctx.state.apply_cloud_updates(&updates);
                                    let jobs = ctx.state.cloud_folder_refresh_jobs(&updates);
                                    if !jobs.is_empty() { refresh_listings(ctx, jobs); }
                                    tracing::debug!(target:"luma_files::cloud", observed=updates.len(), changed, "原位更新云文件状态");
                                }
                                WorkerEvent::PortableChanged(changed) => {
                                    let jobs = ctx.state.portable_refresh_jobs(&changed);
                                    tracing::debug!(target:"luma_files::portable", dirs=changed.len(), panes=jobs.len(), "更新设备操作涉及的目录");
                                    refresh_listings(ctx, jobs);
                                }
                                WorkerEvent::RefreshPane(pane) => {
                                    let tab = ctx.state.current_tab();
                                    let current = tab.pane(pane);
                                    if (pane == PaneId::Left || tab.dual_pane) && !current.pending_navigation {
                                        let path = current.current_path.clone();
                                        let select = current.pending_select.clone();
                                        send_navigate(ctx, pane, path, select);
                                    }
                                }
                                WorkerEvent::UndoSummary(summary, redo) => {
                                    ctx.state.last_redo_label = redo;
                                    ctx.state.last_undo_label = summary;
                                }
                                WorkerEvent::CrossVolumeBackupsLoaded(list) => {
                                    ctx.state.cross_vol_backups = list;
                                    ctx.state.cross_vol_confirm_discard_id = None;
                                }
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM);
                }
                crate::shell_ext::cancel_hover_prewarm();
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        if ctx.state.floating_anchor().is_some() {
                            let mut physical = POINT { x: sx, y: sy };
                            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetPhysicalCursorPos(&mut physical) };
                            menu_wheel(ctx, physical, delta);
                            return;
                        }
                        // 1. Modals capture and consume ALL wheel events (zero bleed-through!)
                        let eff_ml_modal = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                        if matches!(ctx.state.active_popup, ActivePopup::QuickLookModal) {
                            let max_q = ctx.renderer.quick_look_max_scroll.max(0.0);
                            let raw = ctx.state.quick_look_scroll_y - delta * 0.5;
                            ctx.state.quick_look_scroll_y = raw.clamp(0.0, max_q);
                            let over = if raw < 0.0 { -raw } else if raw > max_q { max_q - raw } else { 0.0 };
                            if eff_ml_modal > 0 && over.abs() > 0.5 {
                                ctx.state.overscroll_quick_look.push_impulse(over);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            return;
                        }
                        if matches!(ctx.state.active_popup, ActivePopup::SettingsModal) {
                            let max_st = ctx.renderer.settings_max_scroll.max(0.0);
                            let raw = ctx.state.settings_scroll_y - delta * 0.5;
                            ctx.state.settings_scroll_y = raw.clamp(0.0, max_st);
                            let over = if raw < 0.0 { -raw } else if raw > max_st { max_st - raw } else { 0.0 };
                            if eff_ml_modal > 0 && over.abs() > 0.5 {
                                ctx.state.overscroll_settings.push_impulse(over);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            return;
                        }
                        if ctx.state.active_popup == ActivePopup::OpenWithModal {
                            if let Some(m) = ctx.state.open_with.as_mut() {
                                let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                                m.with_rows(|c, rows| c.wheel(bounds, rows, delta));
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            return;
                        }
                        if matches!(ctx.state.active_popup, ActivePopup::ColumnChooserModal) {
                            let max_cc = ctx.renderer.col_chooser_max_scroll.max(0.0);
                            let raw = ctx.state.col_chooser_scroll_y - delta * 0.5;
                            ctx.state.col_chooser_scroll_y = raw.clamp(0.0, max_cc);
                            let over = if raw < 0.0 { -raw } else if raw > max_cc { max_cc - raw } else { 0.0 };
                            if eff_ml_modal > 0 && over.abs() > 0.5 {
                                ctx.state.overscroll_col_chooser.push_impulse(over);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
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
                                let max_sb = ctx.renderer.sidebar_max_scroll.max(0.0);
                                let raw = ctx.state.sidebar_scroll_y - delta * 0.45;
                                ctx.state.sidebar_scroll_y = raw.clamp(0.0, max_sb);
                                let over = if raw < 0.0 { -raw } else if raw > max_sb { max_sb - raw } else { 0.0 };
                                let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                                if max_sb > 0.5 {
                                    ctx.state.scrollbar_expand_sidebar.animate_to(1.0, 140.0, false);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                                if eff_ml > 0 && over.abs() > 0.5 {
                                    ctx.state.overscroll_sidebar.push_impulse(over);
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
                                }
                                return;
                            }
                        }
                        // 4. Right Preview Pane captures wheel events to scroll preview content
                        if ctx.state.preview_open && !ctx.state.details_mode {
                            let (pl, pt_y, pr, pb) = ctx.renderer.preview_pane_rect;
                            if fx >= pl && fx <= pr && fy >= pt_y && fy <= pb {
                                let max_p = ctx.renderer.preview_max_scroll.max(0.0);
                                let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                                let base = if eff_ml == 0 {
                                    ctx.state.preview_scroll_y
                                } else {
                                    ctx.state.preview_scroll_target_y
                                };
                                let raw = base - delta * 0.55;
                                let next_t = raw.clamp(0.0, max_p);
                                ctx.state.preview_scroll_target_y = next_t;
                                let over = if raw < 0.0 { -raw } else if raw > max_p { max_p - raw } else { 0.0 };
                                if eff_ml == 0 {
                                    ctx.state.preview_scroll_y = next_t;
                                } else {
                                    if over.abs() > 0.5 {
                                        ctx.state.overscroll_preview.push_impulse(over);
                                    }
                                    kick_motion_timer(hwnd, ctx.state.motion_level);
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
                        if (wparam.0 & 0x0008) != 0 {
                            if !matches!(ctx.state.active_popup, ActivePopup::None) { return; }
                            let next = ctx.state.active_view().wheel_zoom(&mut ctx.view_wheel_remainder, delta as i32);
                            if next != ctx.state.active_view() {
                                ctx.state.activate_pane(target_pane);
                                choose_file_view(ctx, next);
                            }
                            return;
                        }
                        ctx.view_wheel_remainder = 0;
                        // D4: Shift+MouseWheel scrolls Details columns horizontally when extra columns overflow
                        if (wparam.0 & 0x0004) != 0 && ctx.state.active_view() == ViewStyle::Details {
                            let max_hx = match target_pane {
                                PaneId::Left => ctx.renderer.details_max_scroll_x_left,
                                PaneId::Right => ctx.renderer.details_max_scroll_x_right,
                            };
                            if max_hx > 0.5 {
                                let p = ctx.state.current_tab_mut().pane_mut(target_pane);
                                p.details_scroll_x = (p.details_scroll_x - delta * 0.65).clamp(0.0, max_hx);
                                return;
                            }
                        }
                        let max_s = ctx.renderer.max_scroll_for(target_pane).max(0.0);
                        let ml = ctx.state.motion_level;
                        let eff_ml = shell_core::anim::effective_motion_level().min(ml as u8);
                        let p = ctx.state.current_tab_mut().pane_mut(target_pane);
                        let base = if eff_ml == 0 { p.scroll_y } else { p.scroll_target_y };
                        let pan = touch::scroll_dip(hwnd);
                        let raw_next = if let Some(dy) = pan {
                            let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as f32 / 96.;
                            let next = p.scroll_y - dy * scale;
                            if next <= 0. || next >= max_s { touch::stop_scroll(hwnd); }
                            next
                        } else { base - delta * 0.55 };
                        let next_t = raw_next.clamp(0.0, max_s);
                        p.scroll_target_y = next_t;
                        let over_delta = if raw_next < 0.0 {
                            -raw_next
                        } else if raw_next > max_s {
                            max_s - raw_next
                        } else {
                            0.0
                        };
                        if eff_ml == 0 || pan.is_some() {
                            p.scroll_y = next_t;
                        } else {
                            if over_delta.abs() > 0.5 {
                                if target_pane == PaneId::Left {
                                    ctx.state.overscroll_left.push_impulse(over_delta);
                                } else {
                                    ctx.state.overscroll_right.push_impulse(over_delta);
                                }
                            }
                            if max_s > 0.5 {
                                if target_pane == PaneId::Left {
                                    ctx.state.scrollbar_expand_left.animate_to(1.0, 140.0, false);
                                } else {
                                    ctx.state.scrollbar_expand_right.animate_to(1.0, 140.0, false);
                                }
                            }
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let use_sizewe = APP.with(|cell| {
                        cell.try_borrow().ok().is_some_and(|g| g.as_ref().is_some_and(|ctx| {
                            if ctx.col_resize_drag.is_some() || ctx.extra_col_resize_drag.is_some() {
                                return true;
                            }
                            let (hx, hy) = ctx.state.hover_pos;
                            matches!(
                                ctx.renderer.hit_test(hx, hy),
                                Some(HitTarget::ColDivider { .. } | HitTarget::ExtraColDivider { .. })
                            )
                        }))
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        if !ctx.renderer.popup_contains(x, y) {
                            dismiss_menu_on_outside_press(ctx);
                        }
                        let pre_hit_rect = ctx.renderer.hit_test_with_rect(x, y);
                        let pre_hit = pre_hit_rect.as_ref().map(|(t, _)| t.clone());
                        if matches!(pre_hit, Some(HitTarget::OpenWith(luma_ui::open_with::Action::Scroll))) {
                            if let Some(m) = ctx.state.open_with.as_mut() {
                                let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                                need_capture = m.with_rows(|c, rows| c.press_scroll(bounds, rows, x, y));
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            return;
                        }
                        let ink_pressed = trigger_click_ripple(ctx, x, y, pre_hit_rect.as_ref());
                        ctx.state.pressed_pos = Some((x, y));
                        if pre_hit.is_some() {
                            kick_motion_timer(hwnd,ctx.state.motion_level);
                        }
                        let tile = match &pre_hit {
                            Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }
                                | HitTarget::FileCheckbox { pane, idx }) => Some((*pane, *idx)),
                            _ => None,
                        };
                        if ctx.state.tile_motion.set_pressed(tile) {
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        // 行选择可能延迟到抬起，按下时先把键盘交还列表。
                        if matches!(pre_hit, Some(HitTarget::FileRow { .. } | HitTarget::FileNameZone { .. }
                            | HitTarget::FileCheckbox { .. } | HitTarget::PaneBlank(_)))
                            && (ctx.state.search_focused() || ctx.state.editing_address())
                        {
                            tracing::debug!(target: "luma_files::handoff", "input focus to list");
                            ctx.state.clear_input_focus();
                        }
                        ctx.state.kb_focus_idx = None;
                        ctx.pressed_button = None;
                        ctx.pending_tab_click = None;
                        ctx.pending_row_click = None;
                        ctx.drag_start = None;
                        ctx.pending_collapse_click = None;
                        ctx.marquee_start = None;
                        ctx.scrollbar_drag = None;
                        ctx.state.scrollbar_dragging_pane = None;
                        ctx.sidebar_scrollbar_drag = None;
                        ctx.state.sidebar_scrollbar_dragging = false;
                        ctx.col_resize_drag = None;
                        ctx.extra_col_resize_drag = None;
                        if matches!(pre_hit,Some(HitTarget::ColHeader(_) | HitTarget::PropertyHeader(_))) {
                            for (pane,cols) in &ctx.renderer.headers {
                                if ctx.state.header.press(cols,x,y) {
                                    ctx.state.header_pane=*pane;
                                    ctx.state.activate_pane(*pane);
                                    ctx.pressed_button=pre_hit;
                                    need_capture=true;
                                    break;
                                }
                            }
                            return;
                        }
                        if let Some(ref btn_hit) = pre_hit
                            && is_deferred_button(btn_hit)
                        {
                            ctx.pressed_button = Some(btn_hit.clone());
                            need_capture = true;
                            return;
                        }
                        if let Some(HitTarget::ColDivider { pane, col, start_w }) = pre_hit {
                            close_popup_animated(ctx);
                            ctx.before_resize=Some(ctx.state.col_widths);
                            ctx.state.header_pane=pane;
                            ctx.col_resize_drag = Some((col, x, start_w));
                            unsafe {
                                SetCapture(hwnd);
                            }
                            return;
                        }
                        if let Some(HitTarget::ExtraColDivider { canonical, start_w, .. }) = pre_hit {
                            close_popup_animated(ctx);
                            ctx.extra_col_resize_drag = Some((canonical, x, start_w));
                            unsafe {
                                SetCapture(hwnd);
                            }
                            return;
                        }
                        if let Some(HitTarget::ScrollbarTrack { pane, top, bottom }) = pre_hit {
                            ctx.scrollbar_drag = Some((pane, top, bottom));
                            ctx.state.scrollbar_dragging_pane = Some(pane);
                            if pane == PaneId::Left {
                                ctx.state.scrollbar_expand_left.snap(1.0);
                            } else {
                                ctx.state.scrollbar_expand_right.snap(1.0);
                            }
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_s = ctx.renderer.max_scroll_for(pane);
                            let p = ctx.state.current_tab_mut().pane_mut(pane);
                            p.scroll_y = frac * max_s;
                            p.scroll_target_y = p.scroll_y;
                            unsafe {
                                SetCapture(hwnd);
                            }
                            return;
                        }
                        if let Some(HitTarget::SidebarScrollbarTrack { top, bottom }) = pre_hit {
                            ctx.sidebar_scrollbar_drag = Some((top, bottom));
                            ctx.state.sidebar_scrollbar_dragging = true;
                            ctx.state.scrollbar_expand_sidebar.snap(1.0);
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_sb = ctx.renderer.sidebar_max_scroll.max(0.0);
                            ctx.state.sidebar_scroll_y = (frac * max_sb).clamp(0.0, max_sb);
                            ctx.state.overscroll_sidebar = shell_core::anim::OverscrollRubberBand::rest();
                            unsafe {
                                SetCapture(hwnd);
                            }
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
                        let additive = (wparam.0 & 0x0008) != 0 || is_ctrl_down();
                        let mut handled_selected_row_drag = false;
                        // r139 P0 #10: Tab body uses press-to-arm, release-on-same-tab-to-activate, drag-off-to-cancel (while preserving tab reorder & tear-off).
                        if (matches!(ctx.state.active_popup, ActivePopup::None) || ctx.state.closing_ctx_menu)
                            && let Some(HitTarget::Tab(ti)) = pre_hit
                        {
                            ctx.tab_drag = Some(start_tab_drag(ctx, ti, x, y));
                            ctx.pending_tab_click = Some(ti);
                            handled_selected_row_drag = true;
                        } else if (matches!(ctx.state.active_popup, ActivePopup::None) || ctx.state.closing_ctx_menu)
                            && let Some(HitTarget::FileCheckbox { pane, idx }) = pre_hit
                        {
                            dispatch_hit_target(ctx, HitTarget::FileCheckbox { pane, idx }, x, y);
                            handled_selected_row_drag = true;
                        } else if (matches!(ctx.state.active_popup, ActivePopup::None) || ctx.state.closing_ctx_menu)
                            && let Some(HitTarget::FileNameZone { pane, idx } | HitTarget::FileRow { pane, idx }) = pre_hit
                        {
                            let row_info = {
                                let p = ctx.state.current_tab().pane(pane);
                                ctx.state.row_layout(p, ctx.state.pane_view(p))
                                    .position(idx)
                                    .map(|vis_pos| {
                                        let r = &p.entries[idx];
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
                                    close_popup_animated(ctx);
                                    let srcs = selected_path_list(ctx);
                                    if !srcs.is_empty() {
                                        ctx.drag_start = Some((x, y, pane, srcs));
                                    }
                                    if ctx.state.single_click && sel_cnt==1 && !is_ctrl_down() && !is_shift_down(){
                                        ctx.pending_row_click=Some((pane,idx));
                                    }
                                    if defer_collapse {
                                        ctx.pending_collapse_click = Some((pane, clicked_path, vis_pos));
                                    }
                                    handled_selected_row_drag = true;
                                } else {
                                    // r139 P0 #10: Unselected file row also uses press-to-arm, release-on-same-row-to-select, drag-off-to-cancel.
                                    ctx.pending_row_click = Some((pane, idx));
                                    let is_table_view = matches!(ctx.state.pane_view(ctx.state.current_tab().pane(pane)), ViewStyle::Details | ViewStyle::List);
                                    if matches!(pre_hit, Some(HitTarget::FileNameZone { .. })) || !is_table_view {
                                        ctx.drag_start = Some((x, y, pane, vec![PathBuf::from(clicked_path)]));
                                    } else if ctx.state.current_tab().pane(pane).current_path != "shell:ThisPc" {
                                        ctx.marquee_start = Some(MarqueeDrag::start(&ctx.state, pane, x, y, additive));
                                    }
                                    handled_selected_row_drag = true;
                                }
                            }
                        }
                        if !handled_selected_row_drag && additive
                            && let Some(HitTarget::PaneBlank(pane)) = pre_hit
                        {
                            ctx.state.clear_input_focus();
                            ctx.state.activate_pane(pane);
                            close_popup_animated(ctx);
                            ctx.marquee_start = Some(MarqueeDrag::start(&ctx.state, pane, x, y, true));
                            handled_selected_row_drag = true;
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
                                    ctx.tab_drag = Some(start_tab_drag(ctx, ti, x, y));
                                }
                                Some(HitTarget::FileCheckbox { .. }) => {}
                                Some(HitTarget::FileNameZone { pane, .. }) => {
                                    let srcs = selected_path_list(ctx);
                                    if !srcs.is_empty() {
                                        ctx.drag_start = Some((x, y, pane, srcs));
                                    }
                                }
                                Some(HitTarget::FileRow { pane, idx }) => {
                                    let row_sel = ctx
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
                                    let is_table_view = matches!(ctx.state.pane_view(ctx.state.current_tab().pane(pane)), ViewStyle::Details | ViewStyle::List);
                                    if row_sel || !is_table_view {
                                        let srcs = selected_path_list(ctx);
                                        if !srcs.is_empty() {
                                            ctx.drag_start = Some((x, y, pane, srcs));
                                        }
                                    } else if ctx.state.current_tab().pane(pane).current_path != "shell:ThisPc" {
                                        ctx.marquee_start = Some(MarqueeDrag::start(&ctx.state, pane, x, y, additive));
                                    }
                                }
                                Some(HitTarget::PaneBlank(pane)) => {
                                    ctx.marquee_start = Some(MarqueeDrag::start(&ctx.state, pane, x, y, additive));
                                }
                                _ => {}
                            }
                        }
                        if (ink_pressed && ctx.state.active_popup == ActivePopup::None && !ctx.state.conflict_dialog.is_visible())
                            || ctx.drag_start.is_some()
                            || ctx.tab_drag.is_some()
                            || ctx.marquee_start.is_some()
                            || ctx.scrollbar_drag.is_some()
                            || ctx.sidebar_scrollbar_drag.is_some()
                            || ctx.input_text_drag
                            || ctx.preview_text_drag
                        {
                            need_capture = true;
                        }
                    }
                });
                if need_capture && unsafe { GetCapture() } != hwnd {
                    unsafe { SetCapture(hwnd); }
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
                let mut pending_win_move: Option<(POINT, (i32, i32), bool)> = None;
                let lbtn_down = (wparam.0 & 0x0001) != 0;
                let rbtn_down = (wparam.0 & 0x0002) != 0;
                let mut client_rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut client_rc) };
                let cw = (client_rc.right - client_rc.left).max(0) as f32;
                let ch = (client_rc.bottom - client_rc.top).max(0) as f32;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        if ctx.state.floating_anchor().is_some() {
                            let mut pt = POINT { x: x as i32, y: y as i32 };
                            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetPhysicalCursorPos(&mut pt) }.is_ok() {
                                leave_menu_layers(ctx, pt);
                            }
                            return;
                        }
                        ctx.state.hover_pos = (x, y);
                        if lbtn_down {
                            if ctx.state.pressed_pos.is_some() {
                                ctx.state.pressed_pos = Some((x, y));
                            }
                        } else {
                            let _ = ctx.state.pressed_pos.take();
                            if ctx.state.tile_motion.set_pressed(None) {
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            ctx.pressed_button = None;
                        }
                        if rbtn_down
                            && let Some((press_pane, press_x, press_y, srcs)) = ctx.right_press.as_ref()
                                .map(|p| (p.pane, p.x, p.y, p.sources.clone()))
                        {
                            let dist = (x - press_x).hypot(y - press_y);
                            if dist >= 6.0 || ctx.state.drag_visual.is_some() {
                                if ctx.state.drag_visual.is_none()
                                    && let Err(reason) = TransferSources::validate(&srcs)
                                {
                                    let _ = cancel_all_pointer_drags(ctx);
                                    reject_transfer(ctx, reason);
                                    need_paint = true;
                                    return;
                                }
                                ctx.right_drag_started.get_or_insert_with(Instant::now);
                                let (dest_path, dest_lbl) =
                                    resolve_right_drag_target(ctx, x, y, press_pane, &srcs);
                                let same_drv = dest_path
                                    .as_ref()
                                    .zip(srcs.first())
                                    .map(|(d, s)| same_drive(s, d))
                                    .unwrap_or(true);
                                let effect = crate::drag_effect(
                                    is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
                                );
                                let (is_copy, label) =
                                    crate::format_drag_capsule_feedback_effect(srcs.len(), effect, dest_lbl.as_deref());
                                show_global_drag_capsule(&label, is_copy);
                                ctx.state.drag_visual = Some(DragVisualState {
                                    sources: srcs,
                                    source_pane: press_pane,
                                    cur_x: x,
                                    cur_y: y,
                                    is_copy,
                                    effect,
                                    target_label: dest_lbl,
                                });
                                need_paint = true;
                            }
                            return;
                        }
                        if ctx.state.active_popup == ActivePopup::OpenWithModal
                            && let Some(m) = ctx.state.open_with.as_mut() {
                            let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                            if !lbtn_down && m.chooser.dragging() {
                                m.chooser.release();
                                release_cap = true;
                            }
                            if m.with_rows(|c, rows| c.pointer(bounds, rows, x, y)) {
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                                need_paint = true;
                            }
                            if m.chooser.dragging() { return; }
                        }
                        let hkey = ctx.renderer.hover_key_at(x, y);
                        if ctx.state.set_active_hover_key(hkey) {
                            need_paint = true;
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if ctx.state.hover_select && !lbtn_down && ctx.state.active_popup==ActivePopup::None{
                            unsafe{let _=SetTimer(Some(hwnd),TIMER_SELECT,450,None);}
                        }
                        if matches!(ctx.state.active_popup, ActivePopup::None)
                            && !lbtn_down
                            && ctx.state.ctx_menu_cfg.load_shell_extensions
                        {
                            let hovered_row = match ctx.renderer.hit_test(x, y) {
                                Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) => {
                                    let p = ctx.state.current_tab().pane(pane);
                                    if p.current_path.to_ascii_lowercase().starts_with("shell:") {
                                        None
                                    } else {
                                        p.entries.get(idx).map(|r| {
                                            (r.full_path.to_string_lossy().into_owned(), r.is_dir)
                                        })
                                    }
                                }
                                _ => None,
                            };
                            match crate::shell_ext::update_hover_prewarm_target(hovered_row) {
                                crate::shell_ext::HoverPrewarmAction::ArmTimer => unsafe {
                                    let _ = SetTimer(
                                        Some(hwnd),
                                        TIMER_HOVER_PREWARM,
                                        crate::shell_ext::HOVER_PREWARM_DEBOUNCE_MS as u32,
                                        None,
                                    );
                                },
                                crate::shell_ext::HoverPrewarmAction::CancelTimer => unsafe {
                                    let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM);
                                },
                                crate::shell_ext::HoverPrewarmAction::Keep => {}
                            }
                        } else {
                            crate::shell_ext::cancel_hover_prewarm();
                            unsafe {
                                let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM);
                            }
                        }
                        if !matches!(ctx.state.active_popup, ActivePopup::None)
                            || ctx.state.motion_level != MotionLevel::Off
                        {
                            need_paint = true;
                        }
                        if !lbtn_down && !(rbtn_down && ctx.right_press.is_some()) {
                            if cancel_all_pointer_drags(ctx) {
                                need_paint = true;
                                release_cap = true;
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
                        } else if let Some(mut drag) = ctx.tab_drag {
                            drag.pointer_x=x;
                            let Some(current)=ctx.state.tabs.iter().position(|t|t.id==drag.tab_id) else {
                                ctx.tab_drag=None;ctx.pending_tab_click=None;land_tab(ctx);hide_global_drag_capsule();return;
                            };
                            drag.tab_idx=current;
                            if ctx.state.tabs.len() <= 1 {
                                let mut cur_pt = POINT::default();
                                let _ = unsafe { GetCursorPos(&mut cur_pt) };
                                let raw_dpi = unsafe { GetDpiForWindow(hwnd) };
                                let scale = (raw_dpi.max(96) as f32) / 96.0;
                                let threshold_px = (6.0 * scale).max(6.0);
                                let sdx = (cur_pt.x - drag.start_screen.x) as f32;
                                let sdy = (cur_pt.y - drag.start_screen.y) as f32;
                                if drag.window_moving || sdx.hypot(sdy) >= threshold_px {
                                    let first_move = !drag.window_moving;
                                    drag.window_moving = true;
                                    ctx.pending_tab_click = None;
                                    ctx.state.drag_tab_idx = None;
                                    ctx.state.drag_tab_offset_x = 0.0;
                                    pending_win_move = Some((cur_pt, drag.grab_offset, first_move));
                                    if find_merge_target_window(hwnd, cur_pt).is_some() {
                                        let title = ctx.state.tabs.get(drag.tab_idx)
                                            .map(|t| t.active().display_title())
                                            .unwrap_or_else(|| "标签页".to_string());
                                        show_drag_hint(&format!("合并窗口 · {title}"), false,true);
                                    } else {
                                        hide_global_drag_capsule();
                                    }
                                }
                            } else {
                                let dx = x - drag.start_x;
                                let dy = y - drag.start_y;
                                let detached = y < -18.0 || y > 58.0 || dy.abs() > 38.0 || x < -24. || x > ctx.width + 24.;
                                let returning = drag.detached && !detached;
                                drag.detached = detached;
                                if detached {
                                    ctx.pending_tab_click = None;
                                    land_tab(ctx);
                                    let mut cur_pt = POINT::default();
                                    let _ = unsafe { GetCursorPos(&mut cur_pt) };
                                    let title = ctx.state.tabs.get(drag.tab_idx)
                                        .map(|t| t.active().display_title())
                                        .unwrap_or_else(|| "标签页".to_string());
                                    if find_merge_target_window(hwnd, cur_pt).is_some() {
                                        show_drag_hint(&format!("合并窗口 · {title}"), false,true);
                                    } else {
                                        show_drag_hint(&format!("独立窗口 · {title}"), false,true);
                                    }
                                } else {
                                    hide_global_drag_capsule();
                                    if returning || dx.abs() >= 6.0 || ctx.state.drag_tab_idx.is_some() {
                                        ctx.pending_tab_click = None;
                                        advance_tab_drag(ctx,&mut drag,0.);
                                        kick_motion_timer(hwnd,ctx.state.motion_level);
                                    }
                                }
                            }
                            ctx.tab_drag = Some(drag);
                            need_paint = true;
                        } else if ctx.state.header.held() {
                            ctx.state.header.update(x,motion_timer_ms(ctx.state.motion_level).is_some());
                            kick_motion_timer(hwnd,ctx.state.motion_level);
                            need_paint=true;
                        } else if let Some((col, start_x, start_w)) = ctx.col_resize_drag {
                            if x!=start_x || ctx.state.col_widths.manual {
                                freeze_header_widths(ctx,ctx.state.header_pane);
                                ctx.state.col_widths.set_clamped(col, start_w + (x - start_x));
                            }
                            need_paint = true;
                        } else if let Some((ref canonical, start_x, start_w)) = ctx.extra_col_resize_drag {
                            let next_w = crate::property_columns::clamp_extra_col_width(start_w + (x - start_x));
                            ctx.state.extra_col_widths.insert(canonical.clone(), next_w);
                            need_paint = true;
                        } else if let Some((pane, top, bottom)) = ctx.scrollbar_drag {
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_s = ctx.renderer.max_scroll_for(pane);
                            let p = ctx.state.current_tab_mut().pane_mut(pane);
                            p.scroll_y = frac * max_s;
                            p.scroll_target_y = p.scroll_y;
                            need_paint = true;
                        } else if let Some((top, bottom)) = ctx.sidebar_scrollbar_drag {
                            let frac = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                            let max_sb = ctx.renderer.sidebar_max_scroll.max(0.0);
                            ctx.state.sidebar_scroll_y = (frac * max_sb).clamp(0.0, max_sb);
                            need_paint = true;
                        } else if let Some(drag) = ctx.marquee_start.as_mut() {
                            let (pane, sx, sy) = (drag.pane, drag.x, drag.y);
                            if (x - sx).hypot(y - sy) >= 5.0 || ctx.state.marquee_box.is_some() {
                                ctx.pending_row_click = None;
                                let indices = ctx.renderer.rows_in_rect(pane, sx, sy, x, y);
                                if drag.update(&mut ctx.state, indices) {
                                    ctx.state.marquee_box = Some((pane, sx, sy, x, y));
                                } else {
                                    ctx.marquee_start = None;
                                    ctx.state.marquee_box = None;
                                }
                                need_paint = true;
                            }
                        } else if let Some((sx, sy, src_pane, srcs)) = ctx.drag_start.clone() {
                            let dist = (x - sx).hypot(y - sy);
                            if dist >= 6.0 || ctx.state.drag_visual.is_some() {
                                ctx.pending_collapse_click = None;
                                ctx.pending_row_click = None;
                                if ctx.state.drag_visual.is_none()
                                    && let Err(reason) = TransferSources::validate(&srcs)
                                {
                                    let _ = cancel_all_pointer_drags(ctx);
                                    reject_transfer(ctx, reason);
                                    release_cap = true;
                                    need_paint = true;
                                } else if crate::should_trigger_external_ole_drag(true, lbtn_down, x, y, cw, ch) {
                                    let archive_paths: Vec<String> = srcs
                                        .iter()
                                        .filter_map(|p| {
                                            let raw = p.to_string_lossy().into_owned();
                                            crate::state::is_archive_virtual_path(&raw).then_some(raw)
                                        })
                                        .collect();
                                    if archive_paths.is_empty() {
                                        external_drag_sources = Some((src_pane, srcs));
                                    } else {
                                        start_archive_drag_prep(ctx, src_pane, &srcs, archive_paths);
                                    }
                                    let _ = cancel_all_pointer_drags(ctx);
                                    release_cap = true;
                                    need_paint = true;
                                } else {
                                    let printer_hit = printer_target_at(ctx, x, y);
                                    let (dest_path, dest_lbl) = if printer_hit.is_some() {
                                        (None, printer_hit.as_ref().map(|(_, name)| name.clone()))
                                    } else {
                                        resolve_drop_target(ctx, x, y, src_pane, &srcs)
                                    };
                                    let same_drv = dest_path
                                        .as_ref()
                                        .zip(srcs.first())
                                        .map(|(d, s)| same_drive(s, d))
                                        .unwrap_or(true);
                                    let effect = if printer_hit.is_some() {
                                        DragEffect::Copy
                                    } else {
                                        crate::drag_effect(
                                            is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
                                        )
                                    };
                                    let (is_copy, cap_lbl) = if printer_hit.is_some() {
                                        (true, format!("打印 {} 项 → {}", srcs.len(), dest_lbl.as_deref().unwrap_or("打印机")))
                                    } else {
                                        crate::format_drag_capsule_feedback_effect(
                                            srcs.len(), effect, dest_lbl.as_deref(),
                                        )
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
                                        effect,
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
                if let Some((cur_pt, mut grab_off, first_move)) = pending_win_move {
                    if first_move && unsafe { IsZoomed(hwnd) }.as_bool() {
                        let mut old_rc = RECT::default();
                        let _ = unsafe { GetWindowRect(hwnd, &mut old_rc) };
                        let old_w = (old_rc.right - old_rc.left).max(1) as f32;
                        let ratio = ((cur_pt.x - old_rc.left) as f32 / old_w).clamp(0.15, 0.85);
                        unsafe {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        }
                        let mut new_rc = RECT::default();
                        let _ = unsafe { GetWindowRect(hwnd, &mut new_rc) };
                        let new_w = (new_rc.right - new_rc.left).max(320) as f32;
                        grab_off = ((new_w * ratio).round() as i32, grab_off.1.clamp(8, 40));
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut()
                                && let Some(ctx) = guard.as_mut()
                                && let Some(drag) = ctx.tab_drag.as_mut()
                            {
                                drag.grab_offset = grab_off;
                            }
                        });
                    }
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            cur_pt.x - grab_off.0,
                            cur_pt.y - grab_off.1,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                if release_cap {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if need_paint {
                    repaint(hwnd);
                }
                if let Some((ext_src_pane, ext_srcs)) = external_drag_sources {
                    run_external_drag_out(hwnd, ext_src_pane, ext_srcs, Vec::new(), "external");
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
                        ctx.state.ripples.release_all();
                        if ctx.state.ripples.is_animating() {
                            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            need_paint = true;
                        }
                        if msg == WM_CANCELMODE {
                            dismiss_menu_on_outside_press(ctx);
                            need_paint = true;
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
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            if let Err(reason) = TransferSources::validate(&dropped) {
                                reject_transfer(ctx, reason);
                                return;
                            }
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
                                        let same_drv = filtered
                                            .first()
                                            .map(|s| same_drive(s, &dest))
                                            .unwrap_or(false);
                                        let effect = crate::drag_effect(
                                            is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
                                        );
                                        let cnt = filtered.len();
                                        let category = match effect {
                                            DragEffect::Link => "external_drop_link",
                                            DragEffect::Copy => "external_drop_copy",
                                            DragEffect::Move => "external_drop_move",
                                        };
                                        if !start_copy_or_move_effect(ctx, filtered, dest, effect, category) {
                                            return;
                                        }
                                        set_toast(
                                            ctx,
                                            format!(
                                                "正在{} {} 个外部项目到 {}",
                                                effect.verb(),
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
                let mut pending_tab_release: Option<PendingTabRelease> = None;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        hide_global_drag_capsule();
                        ctx.state.ripples.release_all();
                        if ctx.state.ripples.is_animating() {
                            kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                            need_paint = true;
                        }
                        if ctx.state.tile_motion.set_pressed(None) {
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if ctx.state.pressed_pos.take().is_some() {
                            need_paint = true;
                        }
                        if let Some(m) = ctx.state.open_with.as_mut() && m.chooser.dragging() {
                            m.chooser.release();
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                            need_paint = true;
                        }
                        if ctx.state.header.held() {
                            use luma_ui::details_header::Release;
                            let result=ctx.state.header.release(x,y,motion_timer_ms(ctx.state.motion_level).is_some());
                            if result!=Release::Sort {ctx.pressed_button=None;}
                            if let Release::Reorder(ids)=result {
                                let mut order=crate::property_columns::catalog::selected(ctx.state.visible_cols,&ctx.state.extra_columns,&ctx.state.column_order);
                                let mut iter=ids.iter();
                                for id in &mut order {
                                    if ids.contains(id) && let Some(next)=iter.next(){ *id=next.clone(); }
                                }
                                let saved=ctx.state.save_directory_layout(|c|c.column_order=order.clone());
                                if check_saved(ctx,saved){
                                    tracing::debug!(target:"luma_files::columns",count=order.len(),"列顺序已保存");
                                    ctx.state.column_order=order;
                                }
                            }
                            kick_motion_timer(hwnd,ctx.state.motion_level);
                            need_paint=true;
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
                        if let Some((col,start_x,start_w))=ctx.col_resize_drag.take() {
                            if x!=start_x || ctx.state.col_widths.manual {
                                freeze_header_widths(ctx,ctx.state.header_pane);
                                ctx.state.col_widths.set_clamped(col,start_w+x-start_x);
                            }
                            ctx.before_resize=None;
                            tracing::debug!(target:"luma_files::columns",?col,"列宽已调整");
                            let widths = ctx.state.col_widths;
                            let saved = ctx.state.save_directory_layout(|c| c.col_widths = widths); check_saved(ctx, saved);
                            need_paint = true;
                        }
                        if let Some((key,start_x,start_w))=ctx.extra_col_resize_drag.take() {
                            ctx.state.extra_col_widths.insert(key,crate::property_columns::clamp_extra_col_width(start_w+x-start_x));
                            let ewidths = ctx.state.extra_col_widths.clone();
                            let saved = ctx.state.save_directory_layout(|c| c.extra_col_widths = ewidths); check_saved(ctx, saved);
                            need_paint = true;
                        }
                        if let Some(mut drag) = ctx.tab_drag.take() {
                            let Some(current)=ctx.state.tabs.iter().position(|t|t.id==drag.tab_id) else {
                                land_tab(ctx);return;
                            };
                            drag.tab_idx=current;
                            if ctx.state.drag_tab_idx.is_some() && !drag.detached {
                                drag.pointer_x=x;
                                advance_tab_drag(ctx,&mut drag,0.);
                            }
                            land_tab(ctx);
                            need_paint = true;
                            if drag.window_moving && ctx.state.tabs.len() == 1 {
                                let mut cur_pt = POINT::default();
                                let _ = unsafe { GetCursorPos(&mut cur_pt) };
                                if let Some(payload) = build_merge_tab_payload(&ctx.state, drag.tab_idx, None) {
                                    pending_tab_release = Some(PendingTabRelease::SingleWindowMerge {
                                        payload,
                                        cursor: cur_pt,
                                    });
                                }
                            } else if drag.detached && ctx.state.tabs.len() > 1
                                && let Some(tab) = ctx.state.tabs.get(drag.tab_idx)
                            {
                                let mut cur_pt = POINT::default();
                                let _ = unsafe { GetCursorPos(&mut cur_pt) };
                                let tab_id = tab.id;
                                if let Some(payload) = build_merge_tab_payload(&ctx.state, drag.tab_idx, None) {
                                    pending_tab_release = Some(PendingTabRelease::MultiTabDetachOrMerge {
                                        tab_id,
                                        payload,
                                        cursor: cur_pt,
                                    });
                                }
                            } else if let Some(armed_ti) = pending_tab
                                && armed_ti == drag.tab_idx
                                && ctx.renderer.hit_test(x, y) == Some(HitTarget::Tab(armed_ti))
                            {
                                dispatch_hit_target(ctx, HitTarget::Tab(armed_ti), x, y);
                            }
                        }
                        if ctx.scrollbar_drag.take().is_some() {
                            ctx.state.scrollbar_dragging_pane = None;
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
                        if ctx.sidebar_scrollbar_drag.take().is_some() {
                            ctx.state.sidebar_scrollbar_dragging = false;
                            kick_motion_timer(hwnd, ctx.state.motion_level);
                        }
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
                            if ctx.right_press.is_some() {
                                // 右键拖动由 WM_RBUTTONUP 决定落点菜单，左键抬起不处理。
                            } else if let Some((printer, printer_label)) = printer_target_at(ctx, x, y) {
                                let owner = ctx.hwnd.0 as isize;
                                match start_print_files_to_printer(owner, &drag.sources, &printer) {
                                    Ok(count) => set_toast(ctx, format!("正在打印 {count} 个项目到「{printer_label}」…")),
                                    Err(reason) => set_toast(ctx, reason),
                                }
                            } else if let (Some(dest_dir), Some(lbl)) =
                                resolve_drop_target(ctx, x, y, drag.source_pane, &drag.sources)
                            {
                                let same_drv = drag.sources.first()
                                    .map(|s| same_drive(s, &dest_dir))
                                    .unwrap_or(false);
                                let effect = crate::drag_effect(
                                    is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
                                );
                                let cnt = drag.sources.len();
                                let category = if effect == DragEffect::Link { "alt_drag" } else { "left_drag" };
                                if !start_copy_or_move_effect(ctx, drag.sources, dest_dir, effect, category) {
                                    return;
                                }
                                set_toast(
                                    ctx,
                                    format!("正在{} {} 个项目到 {}", effect.verb(), cnt, lbl),
                                );
                            }
                        } else if let Some((armed_pane, armed_idx)) = pending_row {
                            if let Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) =
                                ctx.renderer.hit_test(x, y)
                                && pane == armed_pane
                                && idx == armed_idx
                            {
                                dispatch_hit_target(ctx, HitTarget::FileRow { pane: armed_pane, idx: armed_idx }, x, y);
                                if ctx.state.single_click && !is_ctrl_down()&&!is_shift_down()&&!is_alt_down(){
                                    activate_row(ctx,pane,idx);
                                }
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
                if let Some(release_action) = pending_tab_release {
                    match release_action {
                        PendingTabRelease::SingleWindowMerge { payload, cursor } => {
                            if let Some(target)=find_merge_target_window(hwnd,cursor) {
                                begin_delivery(hwnd, None, payload, cursor, Some(target));
                            }
                        }
                        PendingTabRelease::MultiTabDetachOrMerge {tab_id,payload,cursor} => {
                            let target=find_merge_target_window(hwnd,cursor);
                            begin_delivery(hwnd,Some(tab_id),payload,cursor,target);
                        }
                    }
                }
                if exec_deferred {
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        ctx.state.ripples.release_all();
                        ctx.pending_collapse_click = None;
                        ctx.state.clear_input_focus();
                        let dbl_hit = ctx.renderer.hit_test(x, y);
                        if ctx.state.active_popup == ActivePopup::OpenWithModal {
                            use luma_ui::open_with::Action;
                            if let Some(HitTarget::OpenWith(Action::Select(id))) = dbl_hit
                                && let Some(m) = ctx.state.open_with.as_mut()
                                && m.confirmed(false) == Some(id) {
                                open_with_action(ctx, Action::Confirm(false));
                            }
                            return;
                        }
                        if let Some(HitTarget::ColDivider { pane, col, .. }) = dbl_hit {
                            if is_shift_down() {
                                ctx.state.col_widths.reset_col(col);
                            } else {
                                freeze_header_widths(ctx,pane);
                                let width = ctx.renderer.auto_fit_col_width(&ctx.state, pane, col);
                                ctx.state.col_widths.set_clamped(col, width);
                            }
                            let widths = ctx.state.col_widths;
                            let saved = ctx.state.save_directory_layout(|c| c.col_widths = widths); check_saved(ctx, saved);
                        } else if let Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) = dbl_hit {
                            if !ctx.state.single_click {activate_row(ctx,pane,idx);}
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HOVER_PREWARM);
                }
                crate::shell_ext::cancel_hover_prewarm();
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        ctx.menu_aim.reset();
                        ctx.state.reset_submenu();
                        cancel_menu_request(ctx);
                        ctx.right_press = None;
                        ctx.right_drag_started = None;
                        ctx.suppress_right_drag_cancel_log = false;
                        let hit = ctx.renderer.hit_test(x as f32, y as f32).map(|target| {
                            target.context_target(|pane, idx| {
                                let p = ctx.state.current_tab().pane(pane);
                                p.entries.get(idx).is_some_and(|row|
                                    p.selected_paths.contains(row.full_path.to_string_lossy().as_ref()))
                            })
                        });
                        match hit {
                            Some(HitTarget::Tab(ti)) => {
                                reset_overlay(ctx);
                                ctx.state.active_popup = ActivePopup::TabContextMenu { x, y, tab_idx: ti };
                                ctx.state.closing_ctx_menu = false;
                                ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
                                ctx.last_anim_tick = Some(Instant::now());
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                                return;
                            }
                            Some(HitTarget::AddressBar) => {
                                if !ctx.state.editing_address() {
                                    let cur = ctx.state.current_tab().active().current_path.clone();
                                    ctx.state.address_input.set_all(cur, true);
                                    ctx.state.invalidate_address_submit();
                                    ctx.state.input_focus = InputFocus::AddressBar;
                                }
                                open_edit_ctx_menu(ctx, x, y);
                                return;
                            }
                            Some(HitTarget::SearchBox) => {
                                if !ctx.state.search_focused() {
                                    let cur_q = ctx.state.current_tab().active().search_query.clone();
                                    ctx.state.search_input.set_all(cur_q, true);
                                    ctx.state.suggestions.search_draft=None;
                                    ctx.state.input_focus = InputFocus::SearchBox;
                                }
                                open_edit_ctx_menu(ctx, x, y);
                                return;
                            }
                            Some(HitTarget::RenameInput) => {
                                open_edit_ctx_menu(ctx, x, y);
                                return;
                            }
                            _ => {
                                ctx.state.clear_input_focus();
                            }
                        }
                        match hit {
                            Some(HitTarget::ColHeader(_) | HitTarget::PropertyHeader(_)) => {
                                reset_overlay(ctx);
                                ctx.state.open_animated_popup(ActivePopup::ColumnMenu { x, y }, x as f32, y as f32);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            Some(HitTarget::FileNameZone { pane, idx } | HitTarget::FileRow { pane, idx }) => {
                                let same_pane = ctx.state.current_tab().active_pane == pane;
                                ctx.state.activate_pane(pane);
                                let info = {
                                    let p = ctx.state.current_tab_mut().pane_mut(pane);
                                    let Some(row) = p.entries.get(idx) else { return };
                                    let full = row.full_path.to_string_lossy().into_owned();
                                    let is_dir = row.is_dir;
                                    if !p.selected_paths.contains(&full) {
                                        p.selected_paths.clear();
                                        p.selected_paths.insert(full.clone());
                                    }
                                    let changed = !same_pane || p.primary_selected.as_deref() != Some(full.as_str());
                                    p.primary_selected = Some(full);
                                    let sources = p.selected_paths.iter().map(PathBuf::from).collect::<Vec<_>>();
                                    (is_dir, sources, changed)
                                };
                                // 右键当前项只打开菜单，不把播放器和文档重置为加载中。
                                if info.2 { request_primary_preview(ctx); }
                                close_popup_animated(ctx);
                                ctx.state.clear_input_focus();
                                ctx.right_press = Some(RightPress {
                                    pane,
                                    x: x as f32,
                                    y: y as f32,
                                    is_dir: info.0,
                                    sources: info.1,
                                });
                                unsafe { let _ = SetCapture(hwnd); }
                            }
                            Some(HitTarget::PaneBlank(pane)) => {
                                open_background_menu(ctx, pane, x, y);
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
                                reset_overlay(ctx);
                                ctx.state.active_popup = ActivePopup::SidebarContextMenu { x, y, path, label };
                                ctx.state.closing_ctx_menu = false;
                                ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                            _ => {
                                close_popup_animated(ctx);
                            }
                        }
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut need_paint = false;
                let mut handled = false;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        let Some(press) = ctx.right_press.take() else { return };
                        handled = true;
                        hide_global_drag_capsule();
                        if let Some(drag) = ctx.state.drag_visual.take() {
                            need_paint = true;
                            let (dest_dir, dest_label) =
                                resolve_right_drag_target(ctx, x as f32, y as f32, press.pane, &drag.sources);
                            if let (Some(dest), Some(label)) = (dest_dir, dest_label) {
                                let same_dir = drag.sources.first()
                                    .and_then(|s| s.parent())
                                    .map(|p| normalize_path_key(&p.to_string_lossy())
                                        == normalize_path_key(&dest.to_string_lossy()))
                                    .unwrap_or(false);
                                let same_drv = drag.sources.first()
                                    .map(|s| same_drive(s, &dest))
                                    .unwrap_or(false);
                                let mut default = crate::drag_effect(
                                    is_ctrl_down(), is_shift_down(), is_alt_down(), same_drv,
                                );
                                let allow_move = !same_dir;
                                if !allow_move && default == DragEffect::Move {
                                    default = DragEffect::Copy;
                                }
                                open_right_drag_menu(
                                    ctx,
                                    x,
                                    y,
                                    press.pane,
                                    dest.to_string_lossy().into_owned(),
                                    label,
                                    drag.sources,
                                    default,
                                    allow_move,
                                );
                            } else {
                                let elapsed_ms = ctx.right_drag_started.take()
                                    .map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                                tracing::info!(
                                    "drag_drop request={} category=right_drag effect=rejected count={} allowed=copy,move,link elapsed_ms={elapsed_ms}",
                                    ctx.state.ctx_menu_session_id, drag.sources.len()
                                );
                            }
                        } else {
                            let elapsed_ms = ctx.right_drag_started.take()
                                .map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                            if elapsed_ms > 0 {
                                tracing::info!(
                                    "drag_drop request={} category=right_drag effect=cancelled count={} allowed=copy,move,link elapsed_ms={elapsed_ms}",
                                    ctx.state.ctx_menu_session_id, press.sources.len()
                                );
                            }
                            let menu_modifiers = if is_shift_down() { 3 } else { 0 };
                            open_file_menu(ctx, press.pane, x, y, press.is_dir, menu_modifiers);
                        }
                    }
                });
                if need_paint {
                    repaint(hwnd);
                }
                if handled && unsafe { GetCapture() } == hwnd {
                    unsafe { let _ = ReleaseCapture(); }
                }
                if handled {
                    LRESULT(0)
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_SYSKEYDOWN => {
                if handle_preview_shortcut(hwnd, wparam, lparam) { return LRESULT(0); }
                let vk = wparam.0 as u16;
                // Shift+F10 以系统键形式到达，与菜单键复用同一目标解析。
                if vk == VK_F10.0 && is_shift_down() {
                    let mut opened = false;
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            if ctx.state.floating_anchor().is_some() {
                                return;
                            }
                            open_context_menu_from_keyboard(ctx);
                            sync_floating_ctx_menu(ctx);
                            opened = true;
                        }
                    });
                    if opened {
                        repaint(hwnd);
                        return LRESULT(0);
                    }
                }
                if is_alt_down() {
                    let mut handled = false;
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            if ctx.state.active_popup!=ActivePopup::None || ctx.ime_composing{return}
                            if vk == VK_RETURN.0 && ctx.state.active_popup == ActivePopup::None
                                && ctx.state.input_focus == InputFocus::None
                            {
                                if lparam.0 & (1 << 30) == 0 {
                                    open_selection_properties(ctx);
                                }
                                handled = true;
                            } else if [VK_LEFT.0,VK_RIGHT.0,VK_UP.0].contains(&vk) {
                                let action=if vk==VK_LEFT.0{HitTarget::NavBack}else if vk==VK_RIGHT.0{HitTarget::NavForward}else{HitTarget::NavUp};
                                dispatch_hit_target(ctx,action,0.,0.);
                                handled=true;
                            } else if vk == 0x44 {
                                let cur = ctx.state.current_tab().active().current_path.clone();
                                ctx.state.address_input.set_all(cur, true);
                                ctx.state.invalidate_address_submit();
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
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        if ctx.state.floating_anchor().is_some() {
                            floating_key(ctx, vk, shift, is_repeat);
                            return;
                        }
                        if ctx.state.active_popup == ActivePopup::QuickLookModal
                            && !ctrl && !shift && !ctx.ime_composing
                            && let PreviewContentUi::Image {pdf_page_count:Some(count),..} = &ctx.state.preview
                        {
                            let page = i32::from(ctx.state.preview_pdf_page);
                            let step = if vk == VK_LEFT.0 || vk == VK_PRIOR.0 { Some(-1) }
                                else if vk == VK_RIGHT.0 || vk == VK_NEXT.0 { Some(1) }
                                else if vk == VK_HOME.0 { Some(-page) }
                                else if vk == VK_END.0 { Some(count.saturating_sub(1).min(u16::MAX as u32) as i32 - page) }
                                else { None };
                            if let Some(delta) = step {
                                if !ctx.state.closing_quicklook {
                                    dispatch_hit_target(ctx, HitTarget::PdfStep(delta), 0., 0.);
                                }
                                return;
                            }
                        }
                        if vk == VK_ESCAPE.0 {
                            let cancelled_drag = cancel_all_pointer_drags(ctx);
                            if !cancelled_drag && ctx.state.active_popup == ActivePopup::None && !ctx.ime_composing
                                && (ctx.state.search_focused() || ctx.state.input_focus == InputFocus::None)
                                && !ctx.state.current_tab().active().search_query.is_empty()
                            {
                                dispatch_hit_target(ctx, HitTarget::ClearSearch, 0., 0.);
                                ctx.state.clear_input_focus();
                            } else if matches!(ctx.state.active_popup, ActivePopup::EditContextMenu { .. }) && !ctx.state.closing_ctx_menu {
                                // First Escape dismisses the edit context menu while preserving inline rename / text focus!
                                dismiss_edit_ctx_menu(ctx);
                                release_cap = true;
                            } else {
                                let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
                                let _ = eff_ml;
                                close_popup_animated(ctx);
                                ctx.state.quick_look_hold_mode = false;
                                ctx.state.clear_input_focus();
                                release_cap = true;
                            }
                        } else if ctx.state.active_popup == ActivePopup::OpenWithModal {
                            use luma_ui::open_with::Action;
                            if ctx.ime_composing { return; }
                            let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                            if let Some(m) = ctx.state.open_with.as_mut() {
                                if ctrl && vk == 0x46 {
                                    let action = if m.chooser.expanded { Action::Search } else { Action::More };
                                    open_with_action(ctx, action);
                                } else if ctrl && m.chooser.searching() {
                                    match vk {
                                        0x41 => m.chooser.search.select_all(),
                                        0x43 | 0x58 => {
                                            let sel = m.chooser.search.selected_text();
                                            if !sel.is_empty() && copy_text_to_clipboard(ctx.hwnd, &sel) && vk == 0x58 {
                                                m.chooser.search.delete_selection();
                                                m.with_rows(|c, rows| c.reset_results(bounds, rows));
                                            }
                                        }
                                        0x56 => if let Some(text) = read_text_from_clipboard(ctx.hwnd) {
                                            m.with_rows(|c, rows| c.input(&text, bounds, rows));
                                        },
                                        _ => {}
                                    }
                                } else if let Some(action) = m.with_rows(|c, rows| c.key(vk, shift, bounds, rows))
                                    && !is_repeat {
                                    open_with_action(ctx, action);
                                }
                                kick_motion_timer(hwnd, ctx.state.motion_level);
                            }
                        } else if ctx.state.input_focus == InputFocus::ColumnChooserSearch && matches!(vk, 0x26 | 0x28) {
                            let delta = if vk == 0x26 { -1 } else { 1 };
                            if ctrl && let Some(id) = ctx.state.col_chooser.cursor.clone() {
                                column_command(ctx, luma_ui::column_chooser::Command::Shift(id, delta));
                            } else {
                                ctx.state.col_chooser_scroll_y = ctx.state.col_chooser.navigate(
                                    &ctx.state.col_chooser_search.text, delta as isize,
                                    ctx.state.col_chooser_scroll_y, ctx.renderer.col_chooser_height);
                            }
                        } else if ctx.state.active_popup == ActivePopup::None && !ctx.ime_composing
                            && (ctx.state.search_focused() || ctx.state.editing_address())
                            && ctrl && !shift && !is_alt_down() && vk == 0x4c {
                            let cur = ctx.state.current_tab().active().current_path.clone();
                            ctx.state.address_input.set_all(cur, true);
                            ctx.state.invalidate_address_submit();
                            ctx.state.input_focus = InputFocus::AddressBar;
                        } else if ctx.state.active_popup == ActivePopup::None && !ctx.ime_composing
                            && (ctx.state.input_focus == InputFocus::None || ctx.state.search_focused() || ctx.state.editing_address())
                            && ((vk == 0x72 && !ctrl) || (ctrl && !shift && !is_alt_down() && matches!(vk, 0x45 | 0x46))) {
                            let q = ctx.state.current_tab().active().search_query.clone();
                            ctx.state.search_input.set_all(q, true);
                            ctx.state.suggestions.search_draft=None;
                            ctx.state.input_focus = InputFocus::SearchBox;
                        } else if ctx.state.active_popup == ActivePopup::None && !ctx.ime_composing
                            && (ctx.state.input_focus == InputFocus::None || ctx.state.search_focused())
                            && ctrl && vk == VK_RETURN.0 && ctx.state.current_tab().active().search_active
                            && !ctx.state.current_tab().active().content_pending {
                            let tab = ctx.state.current_tab();
                            let p = tab.active();
                            if !is_repeat && p.search_more {
                                ctx.engine.send(WorkerCmd::SearchMore {
                                    tab_id: tab.id, pane: tab.active_pane, req_gen: p.active_request_id,
                                });
                                let pane = tab.active_pane;
                                let p = ctx.state.current_tab_mut().pane_mut(pane);
                                p.search_more = false;
                                p.search_status = "搜索中…".into();
                            } else if !is_repeat && !p.structured_search && !p.search_query.trim().is_empty() {
                                let q = format!("({})", p.search_query);
                                let pane = tab.active_pane;
                                ctx.state.current_tab_mut().pane_mut(pane).search_query = q.clone();
                                ctx.state.search_input.set_all(q.clone(), false);
                                unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE); }
                                send_search(ctx, pane, q);
                            }
                        } else if ctx.state.search_focused() && !ctx.ime_composing && ctrl && shift && vk == VK_DELETE.0 {
                            ctx.search_history = Default::default();
                            ctx.state.suggestions.search_draft=None;
                            set_toast(ctx, "已清除本窗口搜索历史");
                        } else if ctx.state.search_focused() && !ctx.ime_composing && !ctrl && matches!(vk,0x26|0x28) {
                            if let Some(q) = ctx.search_history.recall(&ctx.state.search_input.text, vk == VK_UP.0) {
                                ctx.state.search_input.set_all(q, true);
                                sync_search_query(ctx);
                            }
                        } else if ctx.state.input_focus == InputFocus::ColumnChooserSearch && ctrl && vk == VK_RETURN.0 {
                            if !is_repeat { column_command(ctx, luma_ui::column_chooser::Command::Apply); }
                        } else if ctx.state.editing_address() && !ctrl && !is_alt_down() && !ctx.ime_composing
                            && ctx.state.active_popup == ActivePopup::None
                            && (vk == 0x09 || (!shift && (vk == VK_UP.0 || vk == VK_DOWN.0))) {
                            if !is_repeat {
                                if vk == 0x09 && (ctx.state.address_input.text.is_empty()
                                    || ctx.state.address_input.selection_range().is_some()) {
                                    navigation_action(ctx, crate::navigation::Action::Focus(shift));
                                } else {
                                    address_cycle(ctx, vk != 0x09, if vk == 0x09 {shift} else {vk == VK_DOWN.0});
                                }
                            }
                        } else if let Some(action) = crate::navigation::shortcut(
                            vk, ctrl, shift, is_alt_down(), ctx.state.input_focus,
                            ctx.ime_composing || ctx.state.active_popup != ActivePopup::None,
                        ) {
                            if !is_repeat { navigation_action(ctx, action); }
                        } else if ctx.state.input_focus != InputFocus::None {
                            if !matches!(vk, 0x10 | 0x11 | 0x12) {
                                dismiss_edit_ctx_menu(ctx);
                            }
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
                        } else if ctrl && shift && !is_alt_down()
                            && matches!(ctx.state.active_popup, ActivePopup::None)
                            && let Some(next) = ViewStyle::from_layout_shortcut(vk)
                        {
                            ctx.view_wheel_remainder = 0;
                            choose_file_view(ctx, next);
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
                                0x56 => paste_files(ctx),
                                0x41 => {
                                    if ctx.state.preview_focused && !ctx.renderer.cached_preview_body.is_empty() {
                                        let len = ctx.renderer.cached_preview_body.chars().count();
                                        ctx.state.preview_sel_anchor = Some(0);
                                        ctx.state.preview_sel_caret = Some(len);
                                    } else {
                                        let tf = ctx.state.tag_filter;
                                        let tags_snap = ctx.state.tags.clone();
                                        ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
                                        if !ctx.state.collapsed_groups.is_empty() { prune_filtered_tabs(ctx); }
                                    }
                                }
                                0x44 if !is_repeat && shift && ctx.state.input_focus==InputFocus::None => {
                                    let path=ctx.state.current_tab().active().current_path.clone();
                                    change_pin(ctx,path,false);
                                }
                                0x4A if !is_repeat && shift => show_transfer_reports(ctx),
                                0x59 if !is_repeat && !shift => ctx.engine.send(WorkerCmd::RedoLast),
                                0x5A if !is_repeat && !shift => {
                                    ctx.engine.send(WorkerCmd::UndoLast);
                                }
                                0x4C => {
                                    let cur = ctx.state.current_tab().active().current_path.clone();
                                    ctx.state.address_input.set_all(cur, true);
                                    ctx.state.invalidate_address_submit();
                                    ctx.state.input_focus = InputFocus::AddressBar;
                                }
                                0x46 => {
                                    let cur_q = ctx.state.current_tab().active().search_query.clone();
                                    ctx.state.search_input.set_all(cur_q, true);
                                    ctx.state.suggestions.search_draft=None;
                                    ctx.state.input_focus = InputFocus::SearchBox;
                                }
                                0x54 | 0x57 if !is_repeat && !is_alt_down() && !ctx.ime_composing
                                    && ctx.state.active_popup == ActivePopup::None => {
                                    if vk == 0x57 {
                                        if !shift {
                                            dispatch_hit_target(ctx, HitTarget::CloseTab(ctx.state.active_tab_idx), 0., 0.);
                                        }
                                    } else if shift {
                                        if ctx.state.reopen_last_closed_tab().is_some() {
                                            load_new_tab(ctx);
                                            set_toast(ctx, "已恢复关闭的标签页");
                                        }
                                    } else {
                                        dispatch_hit_target(ctx, HitTarget::AddTab, 0., 0.);
                                    }
                                }
                                _ => {}
                            }
                        } else if (vk == VK_LEFT.0 || vk == VK_RIGHT.0)
                            && ctx.state.active_view().grid(ctx.width).is_some()
                            && matches!(ctx.state.active_popup, ActivePopup::None)
                        {
                            move_keyboard_selection(ctx, if vk == VK_LEFT.0 { -2 } else { 2 }, None, shift);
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
                                    let row_is_dir = ctx
                                        .state
                                        .current_tab()
                                        .pane(pane)
                                        .entries
                                        .iter()
                                        .find(|r| r.full_path.to_string_lossy() == sel)
                                        .is_some_and(|r| r.is_dir);
                                    if row_is_dir || pb.is_dir() {
                                        ctx.state.current_tab_mut().pane_mut(pane).navigate_to(sel.clone());
                                        send_navigate(ctx, pane, sel, None);
                                    } else if crate::state::is_supported_archive_path(&pb) {
                                        let virt = crate::state::format_archive_virtual_path(&sel, "");
                                        ctx.state.current_tab_mut().pane_mut(pane).navigate_to(virt.clone());
                                        send_navigate(ctx, pane, virt, None);
                                    } else {
                                        ctx.engine.send(WorkerCmd::OpenDefault { path: pb });
                                    }
                                }
                            }
                        } else if vk == VK_BACK.0 {
                            dispatch_hit_target(ctx,HitTarget::NavBack,0.,0.);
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
                        } else if vk == VK_APPS.0 {
                            open_context_menu_from_keyboard(ctx);
                            sync_floating_ctx_menu(ctx);
                        } else if vk == VK_F5.0 {
                            submit_tags(ctx, None);
                            let pane = ctx.state.current_tab().active_pane;
                            let path = ctx.state.current_tab().active().current_path.clone();
                            send_navigate(ctx, pane, path, None );
                        } else if vk == VK_DELETE.0 {
                            let paths = selected_path_list(ctx);
                            if !paths.is_empty() {
                                let in_recycle = ctx.state.current_tab().active().current_path.eq_ignore_ascii_case("shell:RecycleBinFolder");
                                dispatch_delete_selected(ctx, paths, shift || in_recycle);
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
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            if ctx.space_hold_triggered {
                                close_popup_animated(ctx);
                                ctx.state.quick_look_hold_mode = false;
                            } else if ctx.space_down_at.is_some()
                                && ctx.state.input_focus == InputFocus::None
                            {
                                ctx.state.quick_look_hold_mode = false;
                                if ctx.state.active_popup == ActivePopup::QuickLookModal && !ctx.state.closing_quicklook {
                                    close_popup_animated(ctx);
                                } else {
                                    ctx.state.open_popup(ActivePopup::QuickLookModal);
                                    refresh_registered_preview(ctx);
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
                if APP.with(|cell| cell.try_borrow().is_ok_and(|guard|
                    guard.as_ref().is_some_and(|ctx| ctx.state.floating_anchor().is_some()))) {
                    return LRESULT(0);
                }
                if wparam.0 == 0x0D || wparam.0 == 0x0A {
                    // Enter is already committed once in WM_KEYDOWN(VK_RETURN); ignore WM_CHAR CR/LF to prevent double submit.
                    return LRESULT(0);
                }
                if !is_ctrl_down() {
                    let unit = (wparam.0 & 0xFFFF) as u16;
                    let resolved_ch: Option<char> = if (0xD800..=0xDBFF).contains(&unit) {
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                                if ctx.state.active_popup == ActivePopup::OpenWithModal {
                                    let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
                                    if ch != ' ' && ctx.state.open_with.as_ref().is_some_and(|m| !m.chooser.expanded) {
                                        open_with_action(ctx, luma_ui::open_with::Action::More);
                                    }
                                    if let Some(m) = ctx.state.open_with.as_mut()
                                        && (ch != ' ' || m.chooser.searching()) {
                                        m.with_rows(|c, rows| c.input(s, bounds, rows));
                                        kick_motion_timer(hwnd, ctx.state.motion_level);
                                    }
                                } else if let Some(inp) = ctx.state.active_input_mut() {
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
            windows::Win32::UI::WindowsAndMessaging::WM_NCLBUTTONDOWN
            | windows::Win32::UI::WindowsAndMessaging::WM_NCRBUTTONDOWN => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        dismiss_menu_on_outside_press(ctx);
                    }
                });
                repaint(hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_ACTIVATEAPP | windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
                if wparam.0 & 0xffff != 0 {
                    schedule_zip_check(hwnd);
                    if msg==windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE {
                        APP.with(|cell|{
                            if let Ok(mut guard)=cell.try_borrow_mut()
                                && let Some(ctx)=guard.as_mut()
                                && let Some(pm)=ctx.state.properties_modal.as_mut()
                                && pm.tab==PropsTab::Sharing && pm.sharing.result.is_some() {
                                ctx.engine.send(WorkerCmd::ReadShares{id:pm.sharing.begin(),path:pm.path.clone()});
                            }
                        });
                    }
                }
                if wparam.0 & 0xffff == 0 {
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(ctx) = guard.as_mut()
                        {
                            dismiss_menu_on_outside_press(ctx);
                        }
                    });
                    repaint(hwnd);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        sync_os_reduce_motion(Some(ctx));
                    } else {
                        sync_os_reduce_motion(None);
                    }
                });
                repaint(hwnd);
                LRESULT(0)
            }
            WM_COPYDATA => {
                if lparam.0 == 0 {
                    return LRESULT(0);
                }
                let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
                if cds.dwData != crate::LUMA_FILES_MERGE_TAB_MAGIC
                    || cds.cbData as usize > crate::handoff::LIMIT || cds.cbData == 0
                    || cds.lpData.is_null()
                {
                    return LRESULT(0);
                }
                let bytes = unsafe {
                    std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
                };
                let Ok(payload) = serde_json::from_slice::<crate::MergeTabPayload>(bytes) else {
                    return LRESULT(0);
                };
                let mut accepted = false;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                        let count = ctx.state.tabs.len();
                        let insert_idx = match payload.insert_ratio_x {
                            Some(ratio) if ratio.is_finite() && ctx.renderer.tab_rects.len() == count => {
                                luma_ui::tab_bar::drop_index(&ctx.renderer.tab_rects, ratio.clamp(0., 1.) * ctx.width)
                            }
                            _ => crate::compute_merge_tab_insert_index(count, payload.insert_ratio_x),
                        };
                        tracing::debug!(target:"luma_files::handoff", insert_idx, count, "insert");
                        let left_path = payload.left_path.clone();
                        let right_path = payload.right_path.clone();
                        let dual_pane = payload.dual_pane;
                        let positions=tab_positions(ctx);
                        let arrival=payload.insert_ratio_x.filter(|v|v.is_finite()).map(|x|x*ctx.width);
                        ctx.state.insert_tab_at(
                            insert_idx,
                            left_path.clone(),
                            right_path.clone(),
                            dual_pane,
                            payload.active_pane,
                        );
                        let key = normalize_path_key(&ctx.state.current_tab().active().current_path);
                        if ctx.state.active_view() != payload.view_mode {
                            ctx.state.folder_view_overrides.insert(key, payload.view_mode);
                        }
                        ctx.state.sort_field = payload.sort_col;
                        ctx.state.sort_asc = payload.sort_asc;
                        sync_tab_controls(ctx);
                        reflow_tabs(ctx,positions,arrival);
                        ctx.state.current_tab_mut().pane_mut(PaneId::Left).start_loading();
                        arm_loading_watchdog(ctx.hwnd);
                        send_navigate(ctx, PaneId::Left, left_path, None);
                        if dual_pane {
                            ctx.state.current_tab_mut().pane_mut(PaneId::Right).start_loading();
                            send_navigate(ctx, PaneId::Right, right_path, None);
                        }
                        resume_tab(ctx,payload);
                        accepted = true;
                    }
                });
                if accepted {
                    unsafe {
                        if IsIconic(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(hwnd);
                    }
                    repaint(hwnd);
                    LRESULT(1)
                } else {
                    LRESULT(0)
                }
            }
            WM_CLOSE => {
                let has_xfer = APP.with(|cell| {
                    cell.try_borrow().ok().is_some_and(|g| g.as_ref().is_some_and(|ctx| ctx.engine.has_active_transfer()))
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
                            if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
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
                            if let Ok(guard) = cell.try_borrow() && let Some(ctx) = guard.as_ref() {
                                ctx.engine.cancel_active_transfer();
                            }
                        });
                        // r123 P1: Wait for transfer I/O thread to unwind, close handles, and delete .luma-part.*!
                        let wait_start = std::time::Instant::now();
                        while wait_start.elapsed() < std::time::Duration::from_secs(5) {
                            let still_running = APP.with(|cell| {
                                cell.try_borrow().ok().is_some_and(|g| g.as_ref().is_some_and(|ctx| ctx.engine.has_active_transfer()))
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
                let revoke = unsafe { RevokeDragDrop(hwnd) }.is_ok();
                let flushed = file_engine::interop::flush_clipboard().is_ok();
                tracing::info!("ole_drop_target revoked={revoke} clipboard_flushed={flushed}");
                crate::engine_worker::begin_exit_archive_cache_cleanup("exit");
                let tw = TRANSFER_WIN_HWND.with(|c| c.replace(0));
                if tw != 0 {
                    unsafe { let _ = DestroyWindow(HWND(tw as *mut std::ffi::c_void)); }
                }
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.take() {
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
                        if !crate::config::update_config_field_atomic(|c| {
                            c.saved_tabs = tabs_snap;
                            c.saved_active_tab = active_snap;
                        }) {
                            tracing::warn!("luma-files session save failed");
                        }
                        ctx.engine.send(WorkerCmd::Shutdown);
                    }
                });
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => {
                if msg>=0xc000 && msg==wm_folder_options(){
                    APP.with(|cell|{
                        if let Ok(mut guard)=cell.try_borrow_mut() && let Some(ctx)=guard.as_mut(){
                            if !matches!(ctx.state.active_popup,ActivePopup::None|ActivePopup::SettingsModal|ActivePopup::MoreMenu)
                                || ctx.state.conflict_dialog.is_visible(){
                                set_toast(ctx,"请先完成当前操作，再打开文件夹选项");
                            }else{
                                ctx.state.clear_input_focus();
                                ctx.state.settings_scroll_y=0.;
                                ctx.state.settings_tab=crate::state::SettingsTab::General;
                                ctx.state.settings_indicator.snap(0.,1.);
                                ctx.state.open_popup(ActivePopup::SettingsModal);
                                tracing::debug!(target:"luma_files::popup","settings entry");
                            }
                        }
                    });
                    repaint(hwnd);
                    return LRESULT(0);
                }
                let reload_id = wm_reload_files_config_id();
                if reload_id != 0 && msg == reload_id {
                    if wparam.0==hwnd.0 as usize {return LRESULT(0)}
                    let cfg = load_config();
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() && let Some(ctx) = guard.as_mut() {
                            let need_nav = ctx.state.show_hidden != cfg.show_hidden
                                || ctx.state.show_system != cfg.show_system;
                            ctx.state.show_nav_pane = cfg.show_nav_pane;
                            ctx.state.compact_rows = cfg.compact_rows;
                            ctx.state.show_checkboxes = cfg.show_checkboxes;
                            ctx.state.single_click=cfg.single_click; ctx.state.hover_select=cfg.hover_select; ctx.state.hide_recent = cfg.hide_recent;
                    if ctx.state.hide_recent {ctx.state.quick.visits.clear();}
                    ctx.state.rebuild_quick();
                            ctx.state.icons_only = cfg.icons_only;
                            ctx.state.show_extensions = cfg.show_extensions;
                            ctx.state.show_hidden = cfg.show_hidden;
                            ctx.state.show_system = cfg.show_system;
                            ctx.state.preview_open = cfg.preview_open;
                            ctx.state.details_mode = cfg.details_mode;
                            ctx.state.startup = cfg.startup.min(2);
                            ctx.state.restore_tabs=cfg.restore_tabs_on_startup;
                            ctx.state.sync_panel_anim_targets();
                            kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                            refresh_registered_preview(ctx);
                            ctx.state.visible_cols = cfg.visible_cols;
                            ctx.state.col_widths = cfg.col_widths;
                            ctx.state.extra_columns = cfg.extra_columns;
                            ctx.state.column_order = cfg.column_order;
                            ctx.state.extra_col_widths = cfg.extra_col_widths;
                            apply_recursive_sizes(ctx, cfg.recursive_folder_sizes);
                            ctx.state.group_by = cfg.group_by;
                            ctx.state.layouts.current=None;
                            ctx.state.motion_level = cfg.motion_level;
                            shell_core::anim::set_global_motion_level(cfg.motion_level as u8);
                            ctx.state.default_view = cfg.default_view;
                            ctx.state.open_with_grid = cfg.open_with_grid;
                            if matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. } | ActivePopup::BlankContextMenu { .. }) {
                                cancel_menu_request(ctx);
                                ctx.state.active_popup = ActivePopup::None;
                                ctx.state.clear_menu_extensions();
                                ctx.floating_ctx_armed = None;
                            }
                            ctx.state.ctx_menu_cfg = cfg.context_menu;
                            if wparam.0!=0 {
                                let store=crate::config::load_folder_views();
                                ctx.state.folder_templates=store.templates;
                                ctx.state.layouts.current=None;
                                ctx.state.folder_view_overrides=store.views;
                                ctx.state.template_views=store.template_views;
                                ctx.state.layouts.templates=store.layouts_by_type;
                                ctx.state.layouts.dirs=store.layouts;
                                ctx.state.invalidate_layouts();
                            }
                            if need_nav {
                                ctx.engine.send(WorkerCmd::SetListFilters{include_hidden:ctx.state.show_hidden,include_system:ctx.state.show_system});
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
                let raw = ctx
                    .state
                    .address_input
                    .text
                    .trim()
                    .trim_matches('"')
                    .trim()
                    .to_string();
                if raw.is_empty() {
                    ctx.state.clear_input_focus();
                    return;
                }
                if ctx.state.address_pending.as_ref().is_some_and(|job|job.input==ctx.state.address_input.text) {
                    return;
                }
                if unsafe {SetTimer(Some(ctx.hwnd),TIMER_ADDRESS_PROBE,250,None)}==0 {
                    set_toast(ctx,"暂时无法检查地址，请重试");
                    return;
                }
                ctx.state.suggestions.replace(vec![]);
                let tab = ctx.state.current_tab();
                let tab_id = tab.id;
                let pane = tab.active_pane;
                let p = tab.pane(pane);
                let base_dir = p.current_path.clone();
                let request_id = p.active_request_id;
                ctx.state.invalidate_address_submit();
                let seq = ctx.state.address_submit_seq;
                ctx.state.address_pending = Some(crate::state::AddressPending {
                    started: std::time::Instant::now(),
                    input: ctx.state.address_input.text.clone(),
                    notified:false,
                    tab_id,
                    pane,
                    seq,
                    request_id,
                });
                mark_address(ctx);
                ctx.engine.send(WorkerCmd::ResolveAddress {
                    tab_id,
                    pane,
                    seq,
                    raw,
                    base_dir,
                });
            }
            InputFocus::SearchBox => {
                sync_search_query(ctx);
                unsafe {
                    let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE);
                }
                let pane = ctx.state.current_tab().active_pane;
                let q = ctx.state.search_input.text.clone();
                ctx.state.suggestions.replace(vec![]);
                ctx.state.suggestions.search_draft=Some(q.clone());
                ctx.search_history.push(&q);
                send_search(ctx, pane, q);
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
                            if check_saved(ctx, crate::config::update_folder_alias_atomic(&key, None)) {
                                set_toast(ctx, "已清除自定义别名".to_string());
                            }
                        } else {
                            ctx.state.item_aliases.insert(key.clone(), alias_val.clone());
                            if check_saved(ctx, crate::config::update_folder_alias_atomic(&key, Some(alias_val.clone()))) {
                                set_toast(ctx, format!("已设置别名：{alias_val}"));
                            }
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
            InputFocus::ColumnChooserSearch => {
                use luma_ui::column_chooser::Command;
                let cmd = ctx.state.col_chooser.cursor.clone().map(Command::Toggle).unwrap_or(Command::Apply);
                column_command(ctx, cmd);
            }
            InputFocus::None => {}
        }
    }

    fn finish_listing(ctx: &mut AppContext, ti: usize, side: PaneId) {
        apply_listing(ctx, ti, side);
        let jobs = ctx.state.tabs[ti].ready_portable_refreshes();
        refresh_listings(ctx, jobs);
    }

    fn apply_listing(ctx: &mut AppContext, ti: usize, side: PaneId) {
        let handed_over = ctx.state.tabs[ti].pane(side).handoff.is_some();
        restore_delivery(ctx,ti,side);
        let pane = ctx.state.tabs[ti].pane_mut(side);
        let requested = pane.pending_select.is_some();
        let folder_rename = pane.rename_created_folder.take()
            .is_some_and(|created| pane.pending_select.as_deref() == Some(created.as_str()));
        let selection = pane.select_pending();
        let pruned = prune_selection_to_visible(ctx, ti, side);
        if requested && std::env::var_os("LUMA_LOCATION_PROBE").is_some() {
            tracing::info!("location_probe matched={} filtered={}", selection.is_some(), pruned);
        }
        if ti != ctx.state.active_tab_idx || ctx.state.tabs[ti].active_pane != side {
            return;
        }
        ctx.state.visit_quick(ctx.state.current_tab().active().current_path.clone());
        // D17: Async pre-fetch shell extensions for current folder + representative items before right-click
        {
            let p_ref = ctx.state.tabs[ti].pane(side);
            if !p_ref.current_path.starts_with("shell:") {
                let first_sub = p_ref
                    .entries
                    .iter()
                    .find(|r| r.is_dir)
                    .map(|r| r.full_path.to_string_lossy().into_owned());
                let mut seen_exts = std::collections::HashSet::<String>::new();
                let mut sample_files: Vec<String> = Vec::new();
                for r in p_ref.entries.iter().filter(|r| !r.is_dir) {
                    let ext = r
                        .full_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    if seen_exts.insert(ext) {
                        sample_files.push(r.full_path.to_string_lossy().into_owned());
                        if sample_files.len() >= 12 {
                            break;
                        }
                    }
                }
                if ctx.state.ctx_menu_cfg.load_shell_extensions {
                    crate::shell_ext::prefetch_directory_shell_ext_async(
                        p_ref.current_path.clone(), first_sub, sample_files,
                    );
                }
                // D4: Query enabled Windows Property System extra columns for loaded directory
                if !ctx.state.extra_columns.is_empty() && !p_ref.entries.is_empty() {
                    let tab_id = ctx.state.tabs[ti].id;
                    let req_gen = p_ref.active_request_id;
                    let dir_path = PathBuf::from(&p_ref.current_path);
                    let files: Vec<PathBuf> = p_ref.entries.iter().map(|r| r.full_path.clone()).collect();
                    let columns = ctx.state.extra_columns.clone();
                    ctx.engine.send(WorkerCmd::QueryExtraProperties {
                        tab_id,
                        req_gen,
                        pane: side,
                        dir_path,
                        files,
                        columns,
                    });
                }
            }
        }
        let rename = requested && (std::mem::take(&mut ctx.state.pending_auto_rename) || folder_rename)
            && !ctx.ime_composing && ctx.state.input_focus == InputFocus::None
            && (ctx.state.active_popup == ActivePopup::None || ctx.state.closing_ctx_menu);
        if let Some(path) = selection.filter(|_| !pruned) {
            ensure_path_visible_in_pane(ctx, ti, side, &path);
            let tab = &ctx.state.tabs[ti];
            ctx.reveal_anchor = Some((tab.id, side, path, tab.pane(side).scroll_target_y, grid_viewport(ctx, side)));
            trigger_preview_for_primary(ctx);
            if rename {
                start_inline_rename(ctx);
            }
        } else if handed_over || pruned || ctx.state.tabs[ti].pane(side).primary_selected.is_none() {
            sync_preview_for_active_tab(ctx);
        } else if preview_visible(&ctx.state)
            && ctx.state.tabs[ti].pane(side).primary_selected.as_deref().is_some_and(crate::state::is_archive_virtual_path)
        {
            // 同名成员写回后路径不变，旧预览与在途请求仍需失效。
            tracing::debug!(target:"luma_files::zip","refresh_member_preview");
            request_primary_preview(ctx);
        } else if preview_visible(&ctx.state)
            && matches!(ctx.state.preview,PreviewContentUi::Folder{..} | PreviewContentUi::Loading | PreviewContentUi::Unavailable(_))
            && let Some(sel)=ctx.state.current_tab().active().primary_selected.clone()
            && ctx.state.current_tab().active().entries.iter().any(|row|row.is_dir && row.full_path==std::path::Path::new(&sel))
        {
            // 同一路径的目录内容可能因移动或撤销改变，保留当前画面到新结果抵达。
            ctx.state.advance_preview();
            ctx.engine.send(WorkerCmd::PreviewFile{
                epoch:ctx.state.preview_epoch.clone(),archive_folder:false,req_gen:ctx.state.preview_gen,
                path:PathBuf::from(sel),max_edge:1440,pdf_page:0,
            });
        }
    }

    fn prune_filtered_tabs(ctx: &mut AppContext) {
        let mut changed = false;
        for ti in 0..ctx.state.tabs.len() {
            for side in [PaneId::Left, PaneId::Right] {
                if prune_selection_to_visible(ctx, ti, side)
                    && ti == ctx.state.active_tab_idx && ctx.state.tabs[ti].active_pane == side
                {
                    changed = true;
                }
            }
        }
        if changed {
            sync_preview_for_active_tab(ctx);
        }
    }

    fn prune_selection_to_visible(ctx: &mut AppContext, tab_idx: usize, pane: PaneId) -> bool {
        let p = ctx.state.tabs[tab_idx].pane(pane);
        if p.selected_paths.is_empty() && p.primary_selected.is_none() {
            return false;
        }
        let visible_paths: std::collections::HashSet<String> = ctx.state.selection_for_action(p).into_iter()
            .map(|path| path.to_string_lossy().into_owned()).collect();
        let p = ctx.state.tabs[tab_idx].pane_mut(pane);
        let prev_len = p.selected_paths.len();
        let prev_prim = p.primary_selected.clone();
        p.selected_paths.retain(|sp| visible_paths.contains(sp));
        if let Some(ref prim) = p.primary_selected
            && !visible_paths.contains(prim)
        {
            p.primary_selected = p.selected_paths.iter().next().cloned();
        }
        if p.selected_paths.is_empty() || p.selected_paths.len() != prev_len || p.primary_selected != prev_prim {
            p.selection_anchor = None;
        }
        p.selected_paths.len() != prev_len || p.primary_selected != prev_prim
    }

    fn sync_search_query(ctx: &mut AppContext) {
        if ctx.state.input_focus == InputFocus::ColumnChooserSearch {
            ctx.state.col_chooser_scroll_y = 0.;
            ctx.state.col_chooser.cursor = None;
            ctx.state.overscroll_col_chooser = shell_core::anim::OverscrollRubberBand::rest();
            return;
        }
        if ctx.state.input_focus == InputFocus::SearchBox {
            let q = ctx.state.search_input.text.clone();
            let ti = ctx.state.active_tab_idx;
            let pane = ctx.state.current_tab().active_pane;
            let was_search_active = ctx.state.current_tab().pane(pane).search_active;
            let mut cleared_preview = false;
            if was_search_active && ctx.state.current_tab().pane(pane).search_query != q {
                let tab_id = ctx.state.current_tab().id;
                ctx.engine.send(WorkerCmd::SearchCancel { tab_id, pane });
                let generation = ctx.state.next_req_gen;
                ctx.state.next_req_gen += 1;
                let p = ctx.state.current_tab_mut().pane_mut(pane);
                p.active_request_id = generation;
                p.search_more = false;
                p.search_status.clear();
                p.finish_loading();
                if p.structured_search {
                    p.reset_content();
                    p.entries.clear();
                    cleared_preview = p.primary_selected.is_some();
                    p.clear_selection();
                    p.selection_anchor = None;
                }
            }
            let editing = ctx.state.current_tab_mut().pane_mut(pane);
            editing.search_query = q.clone();
            editing.content_pending = crate::search_expr::explicit_content(&q);
            if cleared_preview || prune_selection_to_visible(ctx, ti, pane) {
                sync_preview_for_active_tab(ctx);
            }
            if q.trim().is_empty() {
                unsafe {
                    let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE);
                }
                if was_search_active {
                    let root = ctx.state.current_tab().pane(pane).current_path.clone();
                    ctx.state.current_tab_mut().pane_mut(pane).search_active = false;
                    send_navigate(ctx, pane, root, None);
                }
                ctx.state.current_tab_mut().pane_mut(pane).search_status.clear();
            } else if crate::search_expr::explicit_content(&q) {
                unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE); }
                let p = ctx.state.current_tab_mut().pane_mut(pane);
                p.search_status = crate::handoff::CONTENT_PROMPT.into();
                p.search_more = false;
            } else {
                unsafe {
                    let tab = ctx.state.current_tab();
                    ctx.pending_search = Some((tab.id, pane, tab.pane(pane).active_request_id));
                    let _ = SetTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE, 180, None);
                }
            }
        }
    }

    // 打印机命名空间中的打印机行作为 Printto 拖放目标，返回打印机名和显示名。
    fn printer_target_at(ctx: &AppContext, x: f32, y: f32) -> Option<(String, String)> {
        match ctx.renderer.hit_test(x, y) {
            Some(HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx }) => {
                let p = ctx.state.current_tab().pane(pane);
                if !p.current_path.eq_ignore_ascii_case("shell:PrintersFolder") {
                    return None;
                }
                let row = p.entries.get(idx)?;
                let name = row.id.strip_prefix("printer:")?.to_string();
                (!name.trim().is_empty()).then(|| (name, row.name.clone()))
            }
            _ => None,
        }
    }

    // 后台逐个调用文件类型的标准 printto 动词，失败通过 WM_PRINT_FAILURE 回报。
    fn start_print_files_to_printer(
        hwnd_raw: isize,
        sources: &[PathBuf],
        printer: &str,
    ) -> Result<usize, &'static str> {
        if sources.is_empty() {
            tracing::info!(category = "printto_drop", count = 0usize, reason = "empty", "printto drop refused");
            return Err("没有可打印的项目");
        }
        if sources.iter().any(|source| !source.is_file()) {
            tracing::info!(category = "printto_drop", count = sources.len(), reason = "non_file", "printto drop refused");
            return Err("只能将文件拖到打印机，文件夹或虚拟项目请先打开或解压");
        }
        let request = NEXT_OLE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let files: Vec<PathBuf> = sources.to_vec();
        let count = files.len();
        let printer_owned = printer.to_owned();
        let spawned = std::thread::Builder::new().name("luma-printto".into()).spawn(move || {
            let mut failed = 0usize;
            let mut first_code = 0i32;
            for (index, file) in files.iter().enumerate() {
                let code = crate::shell_ext::execute_printto(file, &printer_owned, request, index);
                if code != 0 {
                    failed += 1;
                    if first_code == 0 { first_code = code; }
                }
            }
            tracing::info!(
                request,
                category = "printto_drop",
                count,
                failed,
                code = first_code,
                "printto drop finished"
            );
            if failed > 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_PRINT_FAILURE, WPARAM(first_code as usize), LPARAM(0));
                }
            }
        });
        if spawned.is_err() {
            return Err("无法启动打印任务");
        }
        tracing::info!(request, category = "printto_drop", count, "printto drop accepted");
        Ok(count)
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

    /// Opens the inline text-input context menu (`EditContextMenu`) with smooth spring animation.
    fn open_edit_ctx_menu(ctx: &mut AppContext, x: i32, y: i32) {
        reset_overlay(ctx);
        ctx.state.active_popup = ActivePopup::EditContextMenu { x, y };
        ctx.state.closing_ctx_menu = false;
        ctx.state.ctx_menu_anim.open_from(x as f32, y as f32);
        ctx.last_anim_tick = Some(Instant::now());
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    /// Dismisses `EditContextMenu` cleanly (animated when motion > 0) without losing input focus.
    fn dismiss_edit_ctx_menu(ctx: &mut AppContext) {
        if matches!(ctx.state.active_popup, ActivePopup::EditContextMenu { .. }) {
            let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
            if eff_ml > 0 && !ctx.state.closing_ctx_menu {
                ctx.state.closing_ctx_menu = true;
                ctx.state.ctx_menu_anim.close_to_origin();
                ctx.last_anim_tick = Some(Instant::now());
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            } else {
                ctx.state.closing_ctx_menu = false;
                ctx.state.active_popup = ActivePopup::None;
            }
        }
    }

    fn cancel_size_requests(ctx: &mut AppContext) {
        ctx.engine.cancel_dir_sizes();
        for tab in &mut ctx.state.tabs {
            tab.left.size_requests.clear();
            tab.right.size_requests.clear();
        }
    }

    fn apply_recursive_sizes(ctx: &mut AppContext, enabled: bool) {
        if ctx.state.recursive_folder_sizes != enabled {
            ctx.state.recursive_folder_sizes = enabled;
            cancel_size_requests(ctx);
        }
    }

    // 使用实际命中行调度当前视口，滚出视口的任务允许重新请求。
    fn schedule_visible_dir_sizes(ctx: &mut AppContext) {
        if !ctx.state.recursive_folder_sizes
            || !ctx.state.visible_cols.size
        {
            return;
        }
        for side in [PaneId::Left, PaneId::Right] {
            if ctx.state.pane_view(ctx.state.current_tab().pane(side)) != ViewStyle::Details { continue; }
            let tab = ctx.state.current_tab_mut();
            if side == PaneId::Right && !tab.dual_pane {
                continue;
            }
            let tab_id = tab.id;
            let pane = tab.pane_mut(side);
            if pane.current_path.starts_with("shell:") || pane.entries.is_empty() {
                continue;
            }
            let mut rows = Vec::with_capacity(36);
            for hit in &ctx.renderer.hits {
                if let HitTarget::FileRow { pane: owner, idx } = hit.target
                    && owner == side && let Some(row) = pane.entries.get(idx)
                    && row.is_dir && !row.cloud_placeholder && row.size_bytes.is_none()
                {
                    rows.push(idx);
                    if rows.len() == 36 { break; }
                }
            }
            let changed = rows.len() != pane.size_requests.len() || rows.iter().any(|&i| pane.size_requests.get(&pane.entries[i].full_path) != Some(&i));
            if changed {
                pane.size_requests.clear();
                let mut dirs = Vec::with_capacity(rows.len());
                for idx in rows {
                    let path = pane.entries[idx].full_path.clone();
                    pane.size_requests.insert(path.clone(), idx);
                    dirs.push(path);
                }
                ctx.engine.send(WorkerCmd::ComputeDirSizes {
                    tab_id, req_gen: pane.active_request_id, pane: side, dirs,
                });
            }
        }
    }

    /// Stage K r230: Unified popup dismiss — animated context menus smoothly collapse
    /// back to cursor origin instead of snapping away in 1 frame.
    fn dismiss_menu_on_outside_press(ctx: &mut AppContext) {
        if ctx.state.active_popup.is_animated_context_menu() && !ctx.state.closing_ctx_menu {
            tracing::debug!("dismissing menu on outside input");
            close_popup_animated(ctx);
        }
    }

    fn close_popup_animated(ctx: &mut AppContext) {
        if let ActivePopup::RightDragMenu { sources, .. } = &ctx.state.active_popup {
            if !ctx.suppress_right_drag_cancel_log && !ctx.state.closing_ctx_menu {
                let elapsed_ms = ctx.right_drag_started.take()
                    .map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                tracing::info!(
                    "drag_drop request={} category=right_drag effect=cancelled count={} allowed=copy,move,link elapsed_ms={elapsed_ms}",
                    ctx.state.ctx_menu_session_id, sources.len()
                );
            }
        }
        if ctx.state.active_popup == ActivePopup::PropertiesModal {
            if let Some(pm) = &mut ctx.state.properties_modal { pm.scan_token = None; }
        }
        cancel_menu_request(ctx);
        ctx.renderer.discard_popup_hits();
        if ctx.state.active_popup == ActivePopup::OpenWithModal {
            if let Some(m) = ctx.state.open_with.as_mut() {
                if m.chooser.closing { return; }
                m.chooser.closing = true;
                m.chooser.release();
                m.chooser.search.set_focused(false);
                if luma_ui::current_motion_budget().allows_physics_transform {
                    ctx.state.modal_anim.close_to_origin();
                    if ctx.state.modal_anim.active {
                        ctx.last_anim_tick = Some(Instant::now());
                        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                        return;
                    }
                }
            }
            ctx.state.open_with = None;
            ctx.state.active_popup = ActivePopup::None;
            return;
        }
        if ctx.state.active_popup == ActivePopup::QuickLookModal {
            ctx.state.close_quicklook();
            refresh_registered_preview(ctx);
            if ctx.state.closing_quicklook {
                ctx.last_anim_tick = Some(Instant::now());
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            return;
        }
        let is_anim_menu = ctx.state.active_popup.is_animated_context_menu() || ctx.state.active_popup.uses_panel_motion();
        if !is_anim_menu {
            ctx.state.closing_ctx_menu = false;
            ctx.state.active_popup = ActivePopup::None;
            return;
        }
        let eff_ml = shell_core::anim::effective_motion_level().min(ctx.state.motion_level as u8);
        if eff_ml > 0 {
            if !ctx.state.closing_ctx_menu {
                ctx.state.closing_ctx_menu = true;
                ctx.state.ctx_menu_anim.close_to_origin();
                if ctx.state.submenu_anim.opening { ctx.state.submenu_anim.close_to_origin(); }
                ctx.last_anim_tick = Some(Instant::now());
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                sync_floating_ctx_menu(ctx);
            }
        } else {
            if ctx.state.active_popup==ActivePopup::PropertiesModal {
                ctx.state.property_summary=None;
                ctx.state.properties_modal=None;
            }
            ctx.state.closing_ctx_menu = false;
            ctx.state.active_popup = ActivePopup::None;
            sync_floating_ctx_menu(ctx);
        }
    }

    /// Scrolls `pane_id` in `tab_idx` so `target_path` (in actual sorted/filtered `visible_entries` order)
    /// is comfortably visible, synchronizing BOTH `scroll_y` and `scroll_target_y` so inertial scrolling
    /// never pulls the viewport back to its previous position.
    fn ensure_path_visible_in_pane(
        ctx: &mut AppContext,
        tab_idx: usize,
        pane_id: PaneId,
        target_path: &str,
    ) {
        let norm_target = normalize_path_key(target_path);
        let (vis_pos_opt, layout, render_vs) = {
            let Some(tab) = ctx.state.tabs.get(tab_idx) else {
                return;
            };
            let p = tab.pane(pane_id);
            let layout = ctx.state.row_layout(p, ctx.state.pane_view(p));
            let matches = |e: &crate::state::FileRow| normalize_path_key(&e.full_path.to_string_lossy()) == norm_target;
            let pos = p.selection_anchor.filter(|&i| p.entries.get(i).is_some_and(matches))
                .or_else(|| p.entries.iter().position(matches))
                .and_then(|i| layout.position(i));
            (pos, layout, ctx.state.pane_view(p))
        };
        let Some(vis_pos) = vis_pos_opt else {
            return;
        };
        let (pane_w, grid_h) = grid_viewport(ctx, pane_id);
        if let Some(grid) = render_vs.grid(pane_w) {
            let devices = ctx.state.device_grid(&layout, pane_w);
            let p = ctx.state.tabs[tab_idx].pane_mut(pane_id);
            p.scroll_y = devices.as_ref().map_or_else(|| grid.reveal(vis_pos, layout.count(), p.scroll_y, grid_h),
                |g| g.reveal(vis_pos, p.scroll_y, grid_h));
            p.scroll_target_y = p.scroll_y;
            return;
        }
        let rows = luma_ui::file_grid::FileRows::new(grid_h, render_vs == ViewStyle::Details, layout.row_height, layout.height);
        let Some(y) = layout.row_top(layout.original(vis_pos)) else { return };
        let p = ctx.state.tabs[tab_idx].pane_mut(pane_id);
        p.scroll_y = rows.reveal(y, p.scroll_y);
        p.scroll_target_y = p.scroll_y;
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
            let ti = ctx.state.active_tab_idx;
            ensure_path_visible_in_pane(ctx, ti, pane, &p_str);
        }
    }

    fn start_inline_rename(ctx: &mut AppContext) {
        let tab=ctx.state.current_tab();
        if tab.active().selected_paths.len()>1 && !ctx.state.pending_auto_rename {
            let paths=ctx.state.selection_for_action(tab.active());
            if paths.len()>1{
                if paths.iter().any(|p|!p.is_absolute()||p.file_name().is_none()) || tab.active().current_path.starts_with("archive:") || tab.active().current_path.starts_with("shell:"){
                    set_toast(ctx,"请在实际文件夹中进行批量重命名");return;
                }
                ctx.engine.send(WorkerCmd::PrepareRename{tab:tab.id,pane:tab.active_pane,paths});
                return;
            }
        }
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
                close_popup_animated(ctx);
                ctx.state.rename_target_path = Some(pb);
                ctx.state.rename_input.set_rename_target(name, is_dir);
                ctx.state.input_focus = InputFocus::InlineRename;
                let ti = ctx.state.active_tab_idx;
                let pane = ctx.state.current_tab().active_pane;
                ensure_path_visible_in_pane(ctx, ti, pane, &sel);
            }
        }
    }

    fn selected_path_list(ctx: &AppContext) -> Vec<PathBuf> {
        ctx.state.selection_for_action(ctx.state.current_tab().active())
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
                | HitTarget::BtnTogglePreview | HitTarget::BtnToggleDetails
                | HitTarget::BtnMoreMenu
                | HitTarget::AddTab
                | HitTarget::CloseTab(_)
                | HitTarget::SidebarPlace(_)
                | HitTarget::TagAction(_)
                | HitTarget::ToggleSidebarGroup(_)
                | HitTarget::ToggleSidebarDir(_)
                | HitTarget::ColHeader(_) | HitTarget::PropertyHeader(_)
                | HitTarget::OpenWith(_)
                | HitTarget::PreviewOpen(_)
                | HitTarget::PreviewOpenWith
                | HitTarget::PdfStep(_)
                | HitTarget::SheetAction(_)
                | HitTarget::QuickLookClose
                | HitTarget::CopyStatusPath | HitTarget::StopDevice(_) | HitTarget::StopCloud(_) | HitTarget::ShowCategory | HitTarget::TemplateDefault(..)
                | HitTarget::PaneMoveToOther(_)
                | HitTarget::PaneCopyToOther(_)
                | HitTarget::PaneSwap
                | HitTarget::PaneSync
                | HitTarget::PaneSelectDiff(_)
                // r141: In-window popup & context menu items follow press-to-arm, release-on-same-HitTarget-to-execute, drag-off-cancel
                // (BlankAction submenu parents "view"/"sort"/"group_by"/"new_menu"/"new_folder" keep immediate submenu switch).
                | HitTarget::EditCtxAction(_)
                | HitTarget::ViewPick(_)
                | HitTarget::FolderTemplatePick(_)
                | HitTarget::FolderShortcut(_, _)
                | HitTarget::SortPick(_)
                | HitTarget::SortDir(_)
                | HitTarget::GroupByPick(_)
                | HitTarget::NewItem(_)
                | HitTarget::ToggleNavPane
                | HitTarget::ToggleCompact
                | HitTarget::ToggleSingleClick | HitTarget::ToggleHoverSelect | HitTarget::ToggleCheckboxes | HitTarget::ToggleRecent | HitTarget::ToggleIconsOnly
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

    fn open_with_action(ctx: &mut AppContext, action: luma_ui::open_with::Action) {
        use luma_ui::open_with::Action;
        if ctx.state.active_popup != ActivePopup::OpenWithModal { return; }
        let bounds = luma_ui::RectF::new(0., 0., ctx.width, ctx.height);
        let Some(m) = ctx.state.open_with.as_mut() else { return };
        if m.chooser.picking || m.chooser.closing { return; }
        match action {
            Action::Close => close_popup_animated(ctx),
            Action::Pick => {
                m.chooser.picking = true;
                m.chooser.message = None;
                ctx.engine.send(WorkerCmd::PickOpenWith { owner: ctx.hwnd.0 as isize, path: m.file_path.clone() });
            }
            Action::Confirm(remember) => {
                let Some(row_id) = m.confirmed(remember) else { return };
                tracing::debug!(target:"luma_files::open_with", remember, "确认打开");
                ctx.engine.send(WorkerCmd::OpenWithChoice { row_id, remember });
                close_popup_animated(ctx);
            }
            Action::Refresh => {
                ctx.engine.send(WorkerCmd::ListOpenWith { path: m.file_path.clone(), no_association: m.no_association });
            }
            Action::Windows => {
                ctx.engine.send(WorkerCmd::OpenDefaultAppsSettings { owner_hwnd: ctx.hwnd.0 as isize });
                close_popup_animated(ctx);
            }
            Action::More => {
                m.with_rows(|c, rows| c.apply(action, bounds, rows));
                if !m.chooser.loading && !m.chooser.more_loaded {
                    m.chooser.loading = true;
                    m.chooser.message = None;
                    ctx.engine.send(WorkerCmd::MoreOpenWith { path: m.file_path.clone() });
                }
            }
            Action::Grid(grid) => {
                m.with_rows(|c, rows| c.apply(action, bounds, rows));
                if ctx.state.open_with_grid != grid {
                    ctx.state.open_with_grid = grid;
                    check_saved(ctx, crate::config::update_config_field_atomic(|cfg| cfg.open_with_grid = grid));
                }
            }
            Action::Select(_) | Action::Search | Action::Clear => {
                m.with_rows(|c, rows| c.apply(action, bounds, rows));
            }
            Action::Scroll | Action::Body => {}
        }
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn handle_left_click(ctx: &mut AppContext, x: f32, y: f32) {
        let hit = ctx.renderer.hit_test(x, y);
        if !matches!(hit, Some(HitTarget::AddressBar) | Some(HitTarget::SearchBox) | Some(HitTarget::RenameInput) | Some(HitTarget::EditCtxAction(_))) {
            ctx.state.clear_input_focus();
        }
        let Some(hit) = hit else {
            close_popup_animated(ctx);
            return;
        };
        dispatch_hit_target(ctx, hit, x, y);
    }

    fn column_command(ctx: &mut AppContext, command: luma_ui::column_chooser::Command) {
        use luma_ui::column_chooser::Command;
        use crate::property_columns::catalog;
        if !matches!(ctx.state.active_popup, ActivePopup::ColumnChooserModal) { return; }
        ctx.state.input_focus = InputFocus::ColumnChooserSearch;
        match command {
            Command::Focus => ctx.state.col_chooser.cursor = None,
            Command::Cancel => {
                ctx.state.clear_input_focus();
                close_popup_animated(ctx);
            }
            Command::Restore => {
                ctx.state.col_chooser.selected = catalog::selected(Default::default(), &[], &[]);
                ctx.state.col_chooser_search = Default::default();
                sync_search_query(ctx);
            }
            Command::Toggle(_) | Command::Shift(..) => {
                ctx.state.col_chooser.change(&command);
                if ctx.state.col_chooser.cursor.is_some() {
                    ctx.state.col_chooser_scroll_y = ctx.state.col_chooser.navigate(
                        &ctx.state.col_chooser_search.text, 0, ctx.state.col_chooser_scroll_y, ctx.renderer.col_chooser_height);
                }
            }
            Command::Apply => {
                let order = ctx.state.col_chooser.selected.clone();
                let (visible, extra) = catalog::split(&order);
                let saved = ctx.state.save_directory_layout(|cfg| {
                    cfg.visible_cols = visible;
                    cfg.extra_columns = extra.clone();
                    cfg.column_order = order.clone();
                });
                if !check_saved(ctx, saved) { return; }
                tracing::debug!(target:"luma_files::columns", count=order.len(), "列选择已保存");
                ctx.state.visible_cols = visible;
                ctx.state.extra_columns = extra;
                ctx.state.column_order = order;
                ctx.state.clear_input_focus();
                close_popup_animated(ctx);
                ctx.state.invalidate_layouts();
                for tab in &mut ctx.state.tabs {
                    for side in [PaneId::Left, PaneId::Right] {
                        let tab_id = tab.id;
                        let pane = tab.pane_mut(side);
                        pane.details_scroll_x = 0.;
                        if ctx.state.extra_columns.is_empty() || pane.current_path.starts_with("shell:") || pane.entries.is_empty() {continue;}
                        ctx.engine.send(WorkerCmd::QueryExtraProperties {
                            tab_id, req_gen: pane.active_request_id, pane: side,
                            dir_path: PathBuf::from(&pane.current_path),
                            files: pane.entries.iter().map(|r| r.full_path.clone()).collect(),
                            columns: ctx.state.extra_columns.clone(),
                        });
                    }
                }
            }
        }
    }

    fn mark_address(ctx:&mut AppContext) {
        ctx.state.suggestions.seen=Some((ctx.state.address_submit_seq,ctx.state.address_input.text.clone()));
    }

    fn suggest_address(ctx:&mut AppContext,dirs_only:bool) {
        let s=&mut ctx.state;
        if s.search_focused() && !ctx.ime_composing && s.active_popup==ActivePopup::None {
            if s.suggestions.search_draft.as_ref()!=Some(&s.search_input.text){
                s.suggestions.seen=None;
                s.suggestions.search_draft=Some(s.search_input.text.clone());
                s.suggestions.replace(ctx.search_history.suggest(&s.search_input.text));
            }
            return;
        }
        if s.suggestions.search_draft.take().is_some(){s.suggestions.replace(vec![]);}
        if let Some(job)=&s.address_pending {
            if s.editing_address() && job.input==s.address_input.text && !ctx.ime_composing {return}
            s.invalidate_address_submit();
        }
        if !s.editing_address() || ctx.ime_composing || s.active_popup!=ActivePopup::None {
            if s.suggestions.seen.take().is_some(){s.suggestions.replace(vec![]);}
            return;
        }
        if s.suggestions.seen.as_ref().is_some_and(|(id,t)|*id==s.address_submit_seq && *t==s.address_input.text){return}
        s.suggestions.replace(vec![]);
        let text=s.address_input.text.clone();
        s.suggestions.seen=Some((s.address_submit_seq,text.clone()));
        if text.trim().is_empty() || s.address_input.selection_range().is_some()
            || text.starts_with("shell:") || text.starts_with("archive:") {return}
        let tab=s.current_tab();
        let query=crate::navigation::AddressQuery{tab:tab.id,pane:tab.active_pane,session:s.address_submit_seq,
            base:tab.active().current_path.clone(),text,reverse:false,suggest:true,dirs_only,hidden:s.show_hidden};
        let _=ctx.address_jobs.submit(query,ctx.engine.event_handle());
    }

    fn media_action(ctx:&mut AppContext,action:luma_ui::media_transport::Action){
        use luma_ui::media_transport::{Action,Mode};
        if action==Action::Stop {
            ctx.player=None;
            ctx.state.media=Default::default();
        } else if let Some(player)=&ctx.player {
            player.dispatch(action);
        } else if action==Action::Toggle
            && let PreviewContentUi::Media{mime_type,..}=&ctx.state.preview
            && let Some(path)=ctx.state.current_tab().active().primary_selected.as_ref(){
            let video=mime_type.starts_with("video/");
            let tab=ctx.state.current_tab();
            let (l,t,r,b)=ctx.renderer.preview_box_rect;
            let top=ctx.renderer.transport_layout.map_or(b,|layout|layout.opened_top(t));
            ctx.player=crate::playback::Player::start(PathBuf::from(path),video,ctx.hwnd.0 as isize,
                (l,t,r,top),tab.id,tab.active_pane,ctx.engine.event_handle());
            if ctx.player.is_some(){ctx.state.media.mode=Mode::Opening;}
            else{set_toast(ctx,"无法启动播放线程");}
        }
    }

    fn media_input(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->bool {
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        if !matches!(msg,WM_MOUSEMOVE|WM_MOUSELEAVE|WM_LBUTTONDOWN|WM_LBUTTONDBLCLK|WM_LBUTTONUP|
            WM_KILLFOCUS|WM_CANCELMODE|WM_CAPTURECHANGED|WM_RBUTTONDOWN|WM_KEYDOWN|WM_CHAR){return false}
        let mut capture=false;
        let mut release=false;
        let handled=APP.with(|cell|{
            let Ok(mut guard)=cell.try_borrow_mut() else{return false};
            let Some(ctx)=guard.as_mut() else{return false};
            let m=&mut ctx.state.media;
            let layout=ctx.renderer.transport_layout;
            let captured=m.captured();
            if !captured && layout.is_none() && !m.focused{return false}
            let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
            let enabled=ctx.state.active_popup==ActivePopup::None && !ctx.state.conflict_dialog.is_visible();
            let inside=enabled && layout.is_some() && matches!(ctx.renderer.hit_test(x,y),Some(HitTarget::PreviewTransport));
            let mut action=None;
            let consumed=match msg {
                WM_CAPTURECHANGED if !captured=>return false,
                WM_CANCELMODE|WM_KILLFOCUS|WM_CAPTURECHANGED|WM_RBUTTONDOWN=>{
                    m.cancel(); release=captured && msg!=WM_CAPTURECHANGED; false
                }
                WM_MOUSEMOVE|WM_MOUSELEAVE=>{
                    let target=if msg==WM_MOUSEMOVE && (captured || inside){layout}else{None};
                    m.hover(target,x,y);
                    if !captured && !m.animating(){return false}
                    captured
                }
                WM_LBUTTONDOWN|WM_LBUTTONDBLCLK=>{
                    if !inside {
                        if !m.focused{return false}
                        m.cancel();false
                    }else{
                        capture=layout.is_some_and(|l|m.press(l,x,y));
                        capture
                    }
                }
                WM_LBUTTONUP if captured=>{
                    release=true;
                    if let Some(l)=layout.filter(|_|enabled){action=m.release(l,x,y);}
                    else{m.cancel();}
                    true
                }
                WM_CHAR if m.focused && enabled && ctx.state.input_focus==InputFocus::None && matches!(wp.0,13|32)=>return true,
                WM_KEYDOWN if m.focused && enabled && ctx.state.input_focus==InputFocus::None
                    && !is_ctrl_down() && !is_alt_down() && !is_shift_down()=>{
                    action=m.key(wp.0 as u16);
                    if matches!(wp.0,13|32) && lp.0 & (1<<30)!=0{return true}
                    action.is_some()
                }
                _=>return false,
            };
            if let Some(a)=action{media_action(ctx,a);}
            if ctx.state.media.animating(){kick_motion_timer(hwnd,ctx.state.motion_level);}
            repaint(hwnd);
            consumed
        });
        unsafe{
            if capture{let _=SetCapture(hwnd);}
            if release && GetCapture()==hwnd{let _=ReleaseCapture();}
        }
        handled
    }

    fn address_popup_input(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->bool {
        use windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS;
        if !matches!(msg,WM_KEYDOWN|WM_LBUTTONDOWN|WM_RBUTTONDOWN|WM_MOUSEWHEEL|WM_KILLFOCUS|WM_MOUSEMOVE|WM_LBUTTONUP|WM_CAPTURECHANGED|WM_CANCELMODE){return false}
        let mut capture=false;
        let mut release=false;
        let handled=APP.with(|cell|{
            let Ok(mut guard)=cell.try_borrow_mut() else{return false};
            let Some(ctx)=guard.as_mut() else{return false};
            let bar=ctx.state.settings_scrollbar.get_mut();
            if bar.dragging() && matches!(msg,WM_LBUTTONUP|WM_KILLFOCUS|WM_CAPTURECHANGED|WM_CANCELMODE) {
                bar.release();
                release=msg!=WM_CAPTURECHANGED;
                if msg==WM_LBUTTONUP {return true}
            }
            if ctx.state.active_popup==ActivePopup::SettingsModal && !ctx.state.closing_ctx_menu
                && let Some(m)=ctx.renderer.settings_metrics {
                let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
                let offset=match msg {
                    WM_MOUSEMOVE if bar.dragging()=>bar.move_to(m,x,y),
                    WM_LBUTTONDOWN=>bar.press(m,x,y),
                    _=>None
                };
                if let Some(offset)=offset {
                    ctx.state.settings_scroll_y=offset;
                    capture=msg==WM_LBUTTONDOWN;
                    return true;
                }
            }
            if ctx.state.active_popup!=ActivePopup::None || ctx.ime_composing{return false}
            let s=&mut ctx.state;
            let open=(s.editing_address()||s.search_focused())&&!s.suggestions.paths.is_empty();
            if open && let Some(m)=s.suggestions.metrics.get() {
                let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
                let list=&mut s.suggestions;
                let bar=list.scroll.get_mut();
                let offset=match msg {
                    WM_MOUSEMOVE if bar.dragging()=>bar.move_to(m,x,y),
                    WM_LBUTTONDOWN=>bar.press(m,x,y),
                    WM_LBUTTONUP|WM_KILLFOCUS|WM_CAPTURECHANGED|WM_CANCELMODE if bar.dragging()=>{
                        bar.release();
                        release=msg!=WM_CAPTURECHANGED;
                        if msg==WM_LBUTTONUP{return true}
                        None
                    }
                    _=>None
                };
                if let Some(offset)=offset{
                    list.first=((offset/32.).round() as usize).min(list.paths.len().saturating_sub(list.rows.len()));
                    list.highlight=None;
                    capture=msg==WM_LBUTTONDOWN;
                    return true;
                }
            }
            let mut chosen=None;
            if msg==WM_KEYDOWN {
                if !open || is_alt_down() || is_ctrl_down() || is_shift_down(){return false}
                match wp.0 as u16 {
                    v if v==VK_UP.0 || v==VK_DOWN.0=>{s.suggestions.step(v==VK_UP.0);return true;}
                    v if v==VK_ESCAPE.0=>{
                        if s.suggestions.sibling {s.clear_input_focus();}
                        s.suggestions.replace(vec![]);
                        return true;
                    }
                    v if v==VK_RETURN.0=>chosen=s.suggestions.highlight,
                    _=>return false
                }
            } else if msg==WM_MOUSEWHEEL && open {
                let a=&mut s.suggestions;
                let max=a.paths.len().saturating_sub(a.rows.len());
                a.first=if (wp.0>>16) as i16>0 {a.first.saturating_sub(3)}else{(a.first+3).min(max)};
                a.highlight=None;
                return true;
            } else if msg==WM_LBUTTONDOWN {
                let (x,y)=(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32);
                match ctx.renderer.hit_test(x,y) {
                    Some(HitTarget::AddressChoice(i)) if open=>chosen=Some(i),
                    Some(HitTarget::SearchBox) if !open=>{
                        s.suggestions.search_draft=None;
                        return false;
                    }
                    Some(HitTarget::AddressHistory)=>{
                        s.invalidate_address_submit();
                        s.suggestions.replace(vec![]);
                        if !open || s.search_focused() {
                            s.suggestions.search_draft=None;
                            if !s.editing_address(){s.address_input.set_all(s.current_tab().active().current_path.clone(),true);}
                            s.input_focus=InputFocus::AddressBar;
                            let mut recent=crate::navigation::recent(s.current_tab().active(),&s.address_input.text);
                            recent.pop();
                            s.suggestions.replace(recent);
                            s.suggestions.history=true;
                            if s.suggestions.paths.is_empty(){set_toast(ctx,"当前窗格暂无浏览历史");}
                        }
                        mark_address(ctx);
                        return true;
                    }
                    Some(HitTarget::CrumbList(mut parent))=>{
                        if !parent.ends_with('\\'){parent.push('\\');}
                        s.invalidate_address_submit();
                        s.address_input.set_all(parent,false);
                        s.input_focus=InputFocus::AddressBar;
                        suggest_address(ctx,true);
                        return true;
                    }
                    _=>{}
                }
            }
            if let Some(i)=chosen {
                if let Some(value)=s.suggestions.paths.get(i).cloned(){
                    s.suggestions.replace(vec![]);
                    if s.search_focused(){s.search_input.set_all(value,false);}else{s.address_input.set_all(value,false);}
                    commit_active_input(ctx);
                }
                return true;
            }
            if s.search_focused() && matches!(msg,WM_KILLFOCUS|WM_RBUTTONDOWN|WM_LBUTTONDOWN){
                s.suggestions.replace(vec![]);
                if msg==WM_LBUTTONDOWN && matches!(ctx.renderer.hit_test(lp.0 as i16 as f32,(lp.0>>16) as i16 as f32),Some(HitTarget::SearchBox)){
                    s.suggestions.search_draft=None;
                }
                repaint(hwnd);
            }
            if s.editing_address() && matches!(msg,WM_KILLFOCUS|WM_RBUTTONDOWN|WM_LBUTTONDOWN){
                s.suggestions.replace(vec![]);
                s.invalidate_address_submit();
                mark_address(ctx);
                repaint(hwnd);
            }
            false
        });
        unsafe {
            if capture{let _=SetCapture(hwnd);}
            if release{let _=ReleaseCapture();}
        }
        if handled{repaint(hwnd);}
        handled
    }

    fn address_cycle(ctx: &mut AppContext, history: bool, reverse: bool) {
        let text = ctx.state.address_input.text.clone();
        let session = ctx.state.address_submit_seq;
        if let Some(next) = ctx.address_choices.step(session, &text, reverse, history) {
            ctx.state.address_input.set_all(next, false);
            return;
        }
        ctx.state.invalidate_address_submit();
        let session = ctx.state.address_submit_seq;
        let tab = ctx.state.current_tab();
        if history {
            let mut paths = crate::navigation::recent(tab.active(), &text);
            if reverse && paths.len() > 1 { paths.rotate_right(1); }
            if let Some(next) = ctx.address_choices.replace(session, paths, reverse, true) {
                ctx.state.address_input.set_all(next, false);
            } else {
                set_toast(ctx, "当前窗格暂无浏览历史");
            }
        } else {
            let query = crate::navigation::AddressQuery {
                tab:tab.id, pane:tab.active_pane, session, text, reverse, suggest:false, dirs_only:false,
                base:tab.active().current_path.clone(), hidden:ctx.state.show_hidden,
            };
            if !ctx.address_jobs.submit(query, ctx.engine.event_handle()) {
                set_toast(ctx, "正在读取目录，请稍后再试");
            }
        }
    }

    fn sync_tab_controls(ctx: &mut AppContext) {
        unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE); }
        ctx.state.clear_input_focus();
        ctx.state.kb_focus_idx = None;
        let q = ctx.state.current_tab().active().search_query.clone();
        ctx.state.search_input.set_all(q, false);
        ctx.state.breadcrumb_scroll_x = f32::INFINITY;
        ctx.state.sync_panel_anim_targets();
        ensure_active_tab_visible(ctx);
        sync_preview_for_active_tab(ctx);
        kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
    }

    fn load_new_tab(ctx: &mut AppContext) {
        sync_tab_controls(ctx);
        let tab = ctx.state.current_tab();
        let right = tab.dual_pane.then(|| tab.right.current_path.clone());
        let left = tab.left.current_path.clone();
        send_navigate(ctx, PaneId::Left, left, None);
        if let Some(right) = right { send_navigate(ctx, PaneId::Right, right, None); }
    }

    fn close_file_tab(ctx: &mut AppContext, i: usize) {
        if let Some(tab_id) = ctx.state.tabs.get(i).map(|t| t.id) && ctx.state.tabs.len() > 1 {
            let positions=tab_positions(ctx);
            ctx.engine.send(WorkerCmd::CloseTab { tab_id });
            ctx.state.close_tab(i);
            ensure_active_tab_visible(ctx);
            reflow_tabs(ctx,positions,None);
        }
    }

    fn text_action(ctx:&mut AppContext,action:crate::fulltext::Action){
        use crate::fulltext::Action;
        if ctx.state.text_busy && !matches!(action,Action::Pause(true)){return}
        if action==Action::Clear && !ctx.state.text_clear{ctx.state.text_clear=true;return}
        ctx.state.text_clear=false;
        ctx.state.text_serial=ctx.state.text_serial.wrapping_add(1);
        let serial=ctx.state.text_serial;
        ctx.state.text_busy=true;
        let sink=ctx.engine.event_handle();
        let owner=ctx.hwnd.0 as isize;
        if std::thread::Builder::new().name("files-text-index".into()).spawn(move||{
            let result=crate::fulltext::run(action,owner,|info|sink.send(WorkerEvent::TextOverview{serial,done:false,result:Ok(info)}));
            sink.send(WorkerEvent::TextOverview{serial,done:true,result});
        }).is_err(){ctx.state.text_busy=false;set_toast(ctx,"无法启动索引线程");}
    }

    fn refresh_index(ctx:&mut AppContext,start:bool) {
        unsafe {let _=SetTimer(Some(ctx.hwnd),TIMER_TEXT_STATUS,3000,None);}
        ctx.state.text_clear=false;
        text_action(ctx,crate::fulltext::Action::Status);
        if ctx.state.index_busy {return}
        ctx.state.index_busy=true;
        let sink=ctx.engine.event_handle();
        if std::thread::Builder::new().name("files-index-overview".into()).spawn(move ||{
            use crate::index_daemon::*;
            if start {ensure_daemon_running();}
            let mut status=send_request(&DaemonRequest::Status,1500);
            if start && status.is_err() {
                std::thread::sleep(std::time::Duration::from_millis(350));
                status=send_request(&DaemonRequest::Status,1500);
            }
            let info=match status {
                Ok(DaemonResponse::Status{volumes,pending_drives,..})=>Some((volumes,pending_drives)),
                _=>None,
            };
            tracing::debug!(target:"luma_files::index",start,online=info.is_some(),count=info.as_ref().map_or(0,|v|v.0.len()),"overview");
            let storage=crate::index_storage::Storage::read();
            tracing::debug!(target:"luma_files::index",bytes=storage.total().total(),wal=storage.total().wal,incomplete=storage.incomplete,"volume storage");
            sink.send(WorkerEvent::IndexOverview(info,storage));
        }).is_err(){ctx.state.index_busy=false;set_toast(ctx,"无法读取索引状态");}
    }

    fn navigation_action(ctx: &mut AppContext, action: crate::navigation::Action) {
        use crate::navigation::Action;
        tracing::info!(target:"luma_files::navigation", ?action, tab=ctx.state.active_tab_idx, "shortcut");
        match action {
            Action::Window => open_files_window(ctx, ctx.state.current_tab().active().current_path.clone()),
            Action::Folder => dispatch_hit_target(ctx, HitTarget::NewItem("folder"), 0., 0.),
            Action::Maximize => dispatch_hit_target(ctx, HitTarget::WinMaximize, 0., 0.),
            Action::Tab(_) | Action::Cycle(_) => {
                let active = ctx.state.active_tab_idx;
                if let Some(i) = crate::navigation::target(action, active, ctx.state.tabs.len())
                    && i != active
                {
                    ctx.state.clear_input_focus();
                    ctx.state.kb_focus_idx = None;
                    dispatch_hit_target(ctx, HitTarget::Tab(i), 0., 0.);
                }
            }
            Action::FitColumns => {
                if ctx.state.active_view() != ViewStyle::Details {
                    set_toast(ctx, "请在详细信息视图中调整列宽");
                    return;
                }
                let pane = ctx.state.current_tab().active_pane;
                use DetailsColKind as C;
                let mut widths = ctx.state.col_widths;
                for col in [C::Name,C::Modified,C::Created,C::FileType,C::Extension,C::Size,C::Tag] {
                    widths.set_clamped(col, ctx.renderer.auto_fit_col_width(&ctx.state, pane, col));
                }
                widths.manual = true;
                ctx.state.col_widths = widths;
                for key in &ctx.state.extra_columns {
                    let width = ctx.renderer.fit_extra_column(&ctx.state, pane, key);
                    ctx.state.extra_col_widths.insert(key.clone(), width);
                }
                let extra = ctx.state.extra_col_widths.clone();
                let saved = ctx.state.save_directory_layout(|cfg| {
                    cfg.col_widths = widths;
                    cfg.extra_col_widths = extra;
                });check_saved(ctx,saved);
            }
            Action::Reveal => {
                let tab = ctx.state.current_tab();
                let (tab_id, pane, path) = (tab.id, tab.active_pane, tab.active().current_path.clone());
                if path.eq_ignore_ascii_case("shell:ThisPc") {
                    apply_navigation_branch(ctx, &path, Vec::new());
                    return;
                }
                let dir = PathBuf::from(&path);
                if !dir.is_absolute() || dir.ancestors().count() > crate::navigation::MAX_DEPTH + 1
                    || !ctx.state.sidebar_drives.iter().any(|d|dir.starts_with(&d.path)
                        || dir.ancestors().last().is_some_and(|root|normalize_path_key(&root.to_string_lossy()) == normalize_path_key(&d.path)))
                {
                    set_toast(ctx, "当前目录不在导航树中");
                    return;
                }
                let events = ctx.engine.event_handle();
                let hidden = ctx.state.show_hidden;
                if std::thread::Builder::new().name("files-reveal".into()).spawn(move || {
                    let tree = crate::navigation::branch(&dir, hidden);
                    events.send(WorkerEvent::SidebarBranch { tab_id, pane, path, tree });
                }).is_err() {
                    set_toast(ctx, "无法展开导航树");
                }
            }
            Action::Focus(reverse) => {
                let hits = &ctx.renderer.focusable_hits;
                let group = |hit: &HitTarget| match hit {
                    HitTarget::NavBack | HitTarget::NavForward | HitTarget::NavUp | HitTarget::NavRefresh => 1,
                    HitTarget::SidebarPlace(_) | HitTarget::TagAction(_) => 5,
                    _ => 4,
                };
                let current = match ctx.state.input_focus {
                    InputFocus::AddressBar => 2,
                    InputFocus::SearchBox => 3,
                    _ => ctx.state.kb_focus_idx.and_then(|i|hits.get(i)).map(group).unwrap_or(0),
                };
                for i in 1..=6 {
                    let next = (current + i * if reverse {5} else {1}) % 6;
                    let slot = hits.iter().position(|hit|group(hit)==next);
                    if matches!(next,1|4|5) && slot.is_none() {continue;}
                    ctx.state.clear_input_focus();
                    ctx.state.kb_focus_idx = slot;
                    ctx.state.preview_focused = false;
                    match next {
                        2 => dispatch_hit_target(ctx, HitTarget::AddressBar, 0., 0.),
                        3 => dispatch_hit_target(ctx, HitTarget::SearchBox, 0., 0.),
                        _ => {}
                    }
                    break;
                }
            }
        }
    }

    fn apply_navigation_branch(ctx: &mut AppContext, path: &str, tree: crate::navigation::Tree) {
        let state = &mut ctx.state;
        state.show_nav_pane = true;
        state.this_pc_collapsed = false;
        state.sidebar_folds.snap();
        state.sync_panel_anim_targets();
        for (key, children) in tree {
            state.pending_dirs.remove(&key);
            state.sidebar_dir_children.insert(key.clone(), children);
            state.sidebar_expanded_dirs.insert(key.clone());
            state.sidebar_tree_anim.remove(&key);
        }
        let mut y = 42. + 3. * luma_ui::SIDE_NAV_ROW_STRIDE + if state.quick_access_collapsed {0.} else {state.sidebar_places.len() as f32 * 27.};
        let target = normalize_path_key(path);
        if !path.eq_ignore_ascii_case("shell:ThisPc") {
            y += 24.;
            let mut stack: Vec<_> = state.sidebar_drives.iter().rev().map(|d|(normalize_path_key(&d.path),0)).collect();
            while let Some((key, depth)) = stack.pop() {
                if key == target {break;}
                y += 25.;
                if depth < crate::navigation::MAX_DEPTH && state.sidebar_expanded_dirs.contains(&key)
                    && let Some(children) = state.sidebar_dir_children.get(&key) {
                    stack.extend(children.iter().rev().map(|(_,p)|(normalize_path_key(p),depth+1)));
                }
            }
        }
        state.sidebar_scroll_y = (y - (ctx.height - 164.).max(80.) * 0.45).max(0.);
        kick_motion_timer(ctx.hwnd, state.motion_level);
    }

    fn open_files_window(ctx: &mut AppContext, path: String) {
        let result = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe).arg("--open").arg(path).spawn()
        });
        tracing::info!("menu_action action=new_window ok={}", result.is_ok());
        if let Err(error) = result {
            set_toast(ctx, format!("无法打开新窗口 · {error}"));
        }
    }

    fn dispatch_hit_target(ctx: &mut AppContext, hit: HitTarget, _x: f32, _y: f32) {
        if matches!(ctx.state.active_popup, ActivePopup::MoreMenu)
            && matches!(hit, HitTarget::CmdCut | HitTarget::CmdCopy | HitTarget::CmdPaste |
                HitTarget::CmdRename | HitTarget::CmdZip | HitTarget::CmdDelete | HitTarget::CmdSelectAll |
                HitTarget::CmdInvertSel | HitTarget::CmdClearSel | HitTarget::BtnToggleDual)
        {
            close_popup_animated(ctx);
        }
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
                if i >= ctx.state.tabs.len() {return;}
                ctx.state.invalidate_address_submit();
                ctx.state.invalidate_delete_confirm();
                ctx.state.active_tab_idx = i;
                close_popup_animated(ctx);
                sync_tab_controls(ctx);
            }
            HitTarget::CloseTab(i) => {
                if i >= ctx.state.tabs.len() {return;}
                if ctx.state.tabs.len() == 1 {
                    dispatch_hit_target(ctx, HitTarget::WinClose, 0., 0.);
                    return;
                }
                cancel_size_requests(ctx);
                close_file_tab(ctx, i);
                sync_tab_controls(ctx);
            }
            HitTarget::AddTab => {
                ctx.state.add_tab("shell:ThisPc".into());
                load_new_tab(ctx);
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
                let parent = crate::state::navigation_parent(&cur);
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(parent.clone());
                on_navigated(ctx);
                let select=match crate::state::parse_archive_virtual_path(&cur){
                    Some((archive,member)) if member.is_empty()=>archive,
                    _=>cur,
                };
                send_navigate(ctx,pane,parent,Some(select));
            }
            HitTarget::NavRefresh => {
                submit_tags(ctx, None);
                let pane = ctx.state.current_tab().active_pane;
                let cur = ctx.state.current_tab().pane(pane).current_path.clone();
                send_navigate(ctx, pane, cur, None );
            }
            HitTarget::AddressHistory | HitTarget::CrumbList(_) | HitTarget::AddressChoice(_) => {},
            HitTarget::AddressBar => {
                if !ctx.state.editing_address() {
                    let cur = ctx.state.current_tab().active().current_path.clone();
                    ctx.state.address_input.set_all(cur, true);
                    ctx.state.invalidate_address_submit();
                    ctx.state.input_focus = InputFocus::AddressBar;
                }
                dismiss_edit_ctx_menu(ctx);
                if !matches!(ctx.state.active_popup, ActivePopup::EditContextMenu { .. }) {
                    close_popup_animated(ctx);
                }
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
            HitTarget::StopCloud(id) => {
                if ctx.state.cloud_task.cancel_id(id) {
                    tracing::debug!(target:"luma_files::cloud", id, "底栏请求取消云盘任务");
                    set_toast(ctx, "已请求取消，已生效的设置会保留");
                } else { set_toast(ctx, "原云盘操作已结束或正在取消"); }
            }
            HitTarget::StopDevice(id) => {
                if ctx.state.device_task.cancel_id(id) {
                    tracing::debug!(target:"luma_files::portable", id, "底栏请求取消设备任务");
                    set_toast(ctx, "已请求取消，正在处理的项目可能仍会完成");
                } else { set_toast(ctx, "原设备操作已结束"); }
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
                if !ctx.state.search_focused() {
                    let cur_q = ctx.state.current_tab().active().search_query.clone();
                    ctx.state.search_input.set_all(cur_q, true);
                    ctx.state.input_focus = InputFocus::SearchBox;
                }
                dismiss_edit_ctx_menu(ctx);
                if !matches!(ctx.state.active_popup, ActivePopup::EditContextMenu { .. }) {
                    close_popup_animated(ctx);
                }
            }
            HitTarget::ClearSearch => {
                unsafe {
                    let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE);
                }
                ctx.state.search_input.set_all(String::new(), false);
                let ap = ctx.state.current_tab().active_pane;
                let cur_path = {
                    let p = ctx.state.current_tab_mut().pane_mut(ap);
                    p.search_query.clear();
                    p.content_pending = false;
                    p.search_active = false;
                    p.current_path.clone()
                };
                send_navigate(ctx, ap, cur_path, None);
            }
            button @ (HitTarget::BtnViewMenu | HitTarget::BtnSortMenu | HitTarget::BtnMoreMenu) => {
                let popup = match button {
                    HitTarget::BtnViewMenu => ActivePopup::ViewMenu,
                    HitTarget::BtnSortMenu => ActivePopup::SortMenu,
                    _ => ActivePopup::MoreMenu,
                };
                if ctx.state.active_popup == popup && !ctx.state.closing_ctx_menu {
                    close_popup_animated(ctx);
                } else {
                    let (x, y) = ctx.renderer.hits.iter().find(|h| h.target == button)
                        .map(|h| (if popup == ActivePopup::SortMenu { h.rect.left } else { h.rect.right }, h.rect.bottom + 3.))
                        .unwrap_or((ctx.width - 10., 114.));
                    if ctx.ctx_menu_hwnd.0.is_null() {
                        set_toast(ctx, "无法创建菜单窗口，请重新打开文件管理器");
                        return;
                    }
                    cancel_menu_request(ctx);
                    ctx.state.ctx_menu_session_id = ctx.state.ctx_menu_session_id.wrapping_add(1).max(1);
                    ctx.menu_opened_at = Some(Instant::now());
                    ctx.menu_first_frame_logged = false;
                    ctx.menu_first_rows = 0;
                    ctx.menu_core_logged = false;
                    ctx.menu_ext_logged = false;
                    ctx.menu_source = "toolbar";
                    reset_overlay(ctx);
                    ctx.state.open_animated_popup(popup, x, y);
                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                }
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
            HitTarget::BtnTogglePreview | HitTarget::BtnToggleDetails => {
                let details = matches!(hit, HitTarget::BtnToggleDetails);
                ctx.state.preview_open = !ctx.state.preview_open || ctx.state.details_mode != details;
                ctx.state.details_mode = details;
                sync_preview_for_active_tab(ctx);
                refresh_registered_preview(ctx);
                ctx.state.sync_panel_anim_targets();
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                let value = ctx.state.preview_open;
                check_saved(ctx, crate::config::update_config_field_atomic(|c| { c.preview_open = value; c.details_mode = details; }));
            }
            HitTarget::ToggleSidebarGroup(g) => {
                ctx.state.toggle_sidebar_group(g);
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
            }
            HitTarget::ToggleSidebarDir(path) => {
                if let Some((key,request))=ctx.state.toggle_sidebar_dir(&path){
                    let hidden=ctx.state.show_hidden;
                    let events=ctx.engine.event_handle();
                    let pending=key.clone();
                    if std::thread::Builder::new().name("files-tree".into()).spawn(move||{
                        let result=crate::navigation::directory(std::path::Path::new(&path),hidden).map_err(|err|err.to_string());
                        events.send(WorkerEvent::TreeChildren{key,request,result});
                    }).is_err(){
                        ctx.state.pending_dirs.remove(&pending);
                        set_toast(ctx,"无法读取子目录");
                    }
                }
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::FolderShortcut(pane, path) => {
                if ctx.state.quick.config.file(&path){ctx.engine.send(WorkerCmd::OpenDefault{path:PathBuf::from(path)});return;}
                ctx.state.activate_pane(pane);
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                on_navigated(ctx);
                send_navigate(ctx, pane, path, None);
            }
            HitTarget::SidebarPlace(path) => {
                if ctx.state.quick.config.file(&path){ctx.engine.send(WorkerCmd::OpenDefault{path:PathBuf::from(path)});return;}
                let pane = ctx.state.current_tab().active_pane;
                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                on_navigated(ctx);
                send_navigate(ctx, pane, path, None );
            }
            HitTarget::TagAction(action) => tag_sidebar(ctx, action),
            HitTarget::PaneBar(pid) => {
                ctx.state.activate_pane(pid);
                sync_preview_for_active_tab(ctx);
            }
            HitTarget::PaneSwap => {
                if ctx.state.current_tab().dual_pane {
                    ctx.pending_search = None;
                    ctx.state.swap_panes();
                    tracing::debug!(target:"luma_files::handoff","swap panes");
                    for side in [PaneId::Left, PaneId::Right] {
                        let p = ctx.state.current_tab().pane(side);
                        let snapshot = crate::handoff::Snapshot::for_swap(p);
                        let (path, select) = (p.current_path.clone(), p.pending_select.clone());
                        send_navigate(ctx, side, path, select);
                        resume_pane(ctx, side, snapshot);
                    }
                    sync_tab_controls(ctx);
                }
            }
            HitTarget::PaneSync => {
                let other = ctx.state.current_tab().active_pane.other();
                let next = ctx.state.sync_other_pane_to_active();
                send_navigate(ctx, other, next, None );
            }
            HitTarget::PaneCopyToOther(src_pane) => {
                let dst_pane = src_pane.other();
                let sources = ctx.state.selection_for_action(ctx.state.current_tab().pane(src_pane));
                let dest_dir = PathBuf::from(&ctx.state.current_tab().pane(dst_pane).current_path);
                start_copy_or_move(ctx, sources, dest_dir, false);
            }
            HitTarget::PaneMoveToOther(src_pane) => {
                let dst_pane = src_pane.other();
                let sources = ctx.state.selection_for_action(ctx.state.current_tab().pane(src_pane));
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
            HitTarget::PropertyHeader(key)=>{
                if is_ctrl_down(){
                    ctx.state.search_input.set_all(format!("{key}:"),false);
                    ctx.state.input_focus=InputFocus::SearchBox;
                    return;
                }
                let side=ctx.state.current_tab().active_pane;
                ctx.state.capture_reorder_snapshot(side);
                let p=ctx.state.current_tab_mut().active_mut();
                let asc=!p.property_sort.as_ref().is_some_and(|(k,a)|k==&key&&*a);
                p.property_sort=Some((key,asc));
                p.apply_property_sort();
                let saved=ctx.state.save_directory_layout(|_|{});check_saved(ctx,saved);
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
            }
            HitTarget::ColHeader(field) => {
                let ap = ctx.state.current_tab().active_pane;
                ctx.state.capture_reorder_snapshot(ap);
                ctx.state.toggle_sort(field);
                let saved=ctx.state.save_directory_layout(|_|{});check_saved(ctx,saved);
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::PaneBlank(pane) => {
                ctx.state.activate_pane(pane);
                ctx.state.current_tab_mut().pane_mut(pane).clear_selection();
                trigger_preview_for_primary(ctx);
                close_popup_animated(ctx);
            }
            HitTarget::FileCheckbox { pane, idx } => {
                ctx.state.activate_pane(pane);
                close_popup_animated(ctx);
                let p = ctx.state.current_tab().pane(pane);
                let layout = ctx.state.row_layout(p, ctx.state.pane_view(p));
                if let Some(vis_pos) = layout.position(idx) {
                    let full = p.entries[idx].full_path.to_string_lossy().into_owned();
                    let p = ctx.state.current_tab_mut().pane_mut(pane);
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
                    trigger_preview_for_primary(ctx);
                }
            }
            HitTarget::FileRow { pane, idx } | HitTarget::FileNameZone { pane, idx } => {
                ctx.state.activate_pane(pane);
                close_popup_animated(ctx);
                let ctrl = is_ctrl_down();
                let shift = is_shift_down();
                let p = ctx.state.current_tab().pane(pane);
                let layout = ctx.state.row_layout(p, ctx.state.pane_view(p));
                if let Some(vis_pos) = layout.position(idx) {
                    let full = p.entries[idx].full_path.to_string_lossy().into_owned();
                    let p = ctx.state.current_tab_mut().pane_mut(pane);
                    if shift {
                        let anchor = p.selection_anchor.unwrap_or(vis_pos).min(layout.count() - 1);
                        p.selection_anchor = Some(anchor);
                        let lo = anchor.min(vis_pos);
                        let hi = anchor.max(vis_pos);
                        p.selected_paths.clear();
                        for pos in lo..=hi {
                            p.selected_paths.insert(p.entries[layout.original(pos)].full_path.to_string_lossy().into_owned());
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
                ctx.view_wheel_remainder = 0;
                choose_file_view(ctx, v);
                close_popup_animated(ctx);
            }
            HitTarget::SettingsStartup(value)=>{
                if check_saved(ctx,crate::config::update_config_field_atomic(|c|{
                    c.startup=if value==3 {0}else{value};
                    c.restore_tabs_on_startup=value==0;
                })){
                    ctx.state.startup=if value==3 {0}else{value};
                    ctx.state.restore_tabs=value==0;
                }
            }
            HitTarget::SettingsResetFolder=>{
                let key=normalize_path_key(&ctx.state.current_tab().active().current_path);
                let old=ctx.state.active_view();
                if check_saved(ctx,crate::config::update_views(|store|{store.views.remove(&key);store.layouts.remove(&key);})){
                    ctx.state.folder_view_overrides.remove(&key);
                    ctx.state.layouts.dirs.remove(&key);
                    ctx.state.layouts.current=None;
                    ctx.state.invalidate_layouts();
                    if old!=ctx.state.active_view(){ctx.state.trigger_view_anim(old);}
                    set_toast(ctx,"已恢复此目录的默认布局");
                }
            }
            HitTarget::SettingsDefaultView(v) => {
                ctx.state.default_view = v;
                if check_saved(ctx, crate::config::update_config_field_atomic(|c| c.default_view = v)) {
                    set_toast(ctx, format!("默认视图已设为「{}」", v.label()));
                }
            }
            HitTarget::SettingsMotionLevel(m) => {
                ctx.state.motion_level = m;
                shell_core::anim::set_global_motion_level(m as u8);
                if motion_timer_ms(m).is_none() { ctx.state.snap_all_ui_anims(); }
                if check_saved(ctx, crate::config::update_config_field_atomic(|c| c.motion_level = m)) {
                    set_toast(ctx, format!("动效级别已设为「{}」", m.label()));
                }
            }
            HitTarget::ToggleNavPane => {
                ctx.state.show_nav_pane = !ctx.state.show_nav_pane;
                ctx.state.sync_panel_anim_targets();
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                let v = ctx.state.show_nav_pane;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    close_popup_animated(ctx);
                }
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.show_nav_pane = v));
            }
            HitTarget::ToggleCompact => {
                ctx.state.compact_rows = !ctx.state.compact_rows;
                let v = ctx.state.compact_rows;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    close_popup_animated(ctx);
                }
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.compact_rows = v));
            }
            HitTarget::ShowCategory => {
                ctx.state.settings_tab=crate::state::SettingsTab::View;
                ctx.state.settings_scroll_y=0.;
                ctx.state.settings_indicator.snap(ctx.state.settings_tab as usize as f32,1.);
                ctx.state.open_popup(ActivePopup::SettingsModal);
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
            }
            HitTarget::TemplateDefault(expected,reset) => {
                let pane = ctx.state.current_tab().active();
                let Some(template) = ctx.state.local_template(pane) else { return };
                if template != expected { return; }
                let key = normalize_path_key(&pane.current_path);
                let old = ctx.state.active_view();
                let next = (!reset).then_some(old);
                if check_saved(ctx, crate::config::set_template_view(&key, template, next, crate::daily::Layout::capture(&ctx.state))) {
                    if !reset { ctx.state.folder_view_overrides.remove(&key); ctx.state.layouts.dirs.remove(&key); }
                    ctx.state.layouts.current=None;
                    let layout=crate::daily::Layout::capture(&ctx.state);
                    if reset {ctx.state.layouts.templates.remove(&template);} else {ctx.state.layouts.templates.insert(template,layout);}
                    if reset { ctx.state.template_views.remove(&template); }
                    else { ctx.state.template_views.insert(template, old); }
                    ctx.state.invalidate_layouts();
                    if ctx.state.active_view() != old { ctx.state.trigger_view_anim(old); }
                    tracing::debug!(target:"luma_files::template", ?template, ?next, "同类文件夹默认视图");
                    set_toast(ctx, if reset { format!("已重置「{}」类默认视图",template.category()) }
                        else { format!("已将「{}」设为「{}」类默认视图",old.label(),template.category()) });
                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                }
            }
            HitTarget::ToggleIconsOnly => {
                let next = !ctx.state.icons_only;
                if check_saved(ctx, crate::config::update_config_field_atomic(|c| c.icons_only = next)) {
                    ctx.state.icons_only = next;
                }
            }
            HitTarget::ToggleSingleClick=>{
                let next=!ctx.state.single_click;
                if check_saved(ctx,crate::config::update_config_field_atomic(|c|c.single_click=next)){ctx.state.single_click=next;}
            }
            HitTarget::ToggleHoverSelect=>{
                let next=!ctx.state.hover_select;
                if check_saved(ctx,crate::config::update_config_field_atomic(|c|c.hover_select=next)){ctx.state.hover_select=next;}
            }
            HitTarget::EditSelection=>{
                if let Some(summary)=&ctx.state.property_summary{
                    let paths=summary.paths.clone();
                    let sink=ctx.engine.event_handle();
                    let _=std::thread::Builder::new().name("files-multi-props".into()).spawn(move||{
                        let selection=paths.iter().cloned().map(file_engine::shell::ShellLocation::Path).collect::<Vec<_>>();
                        let result=file_engine::interop::with_transfer_data(&selection,|data|{
                            unsafe {windows::Win32::UI::Shell::SHMultiFileProperties(data,0)}.map_err(|_|file_engine::Error::Unsupported)
                        });
                        if result.is_err(){sink.send(WorkerEvent::Toast("系统不支持一起编辑这些项目，请选择同类文件".into()));}
                    });
                }
            }
            HitTarget::ToggleRecent => {
                let next = !ctx.state.hide_recent;
                if check_saved(ctx, crate::config::update_config_field_atomic(|c| c.hide_recent = next)) {
                    ctx.state.hide_recent = next;
                    if ctx.state.hide_recent {ctx.state.quick.visits.clear();}
                    ctx.state.rebuild_quick();
                    if next {
                        for tab in &mut ctx.state.tabs {
                            for p in [&mut tab.left, &mut tab.right] {
                                if p.current_path.eq_ignore_ascii_case("shell:Home") {
                                    p.entries.clear();
                                    p.clear_selection();
                                    p.reset_content();
                                }
                            }
                        }
                        sync_preview_for_active_tab(ctx);
                    }
                    refresh_panes_at_dir(ctx, std::path::Path::new("shell:Home"));
                }
            }
            HitTarget::ToggleCheckboxes => {
                ctx.state.show_checkboxes = !ctx.state.show_checkboxes;
                let v = ctx.state.show_checkboxes;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    close_popup_animated(ctx);
                }
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.show_checkboxes = v));
            }
            HitTarget::ToggleExtensions => {
                ctx.state.show_extensions = !ctx.state.show_extensions;
                let v = ctx.state.show_extensions;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    close_popup_animated(ctx);
                }
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.show_extensions = v));
            }
            HitTarget::ToggleHidden => {
                ctx.state.show_hidden = !ctx.state.show_hidden;
                let v = ctx.state.show_hidden;
                if ctx.state.active_popup == ActivePopup::ViewMenu {
                    close_popup_animated(ctx);
                }
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.show_hidden = v));
                ctx.engine.send(WorkerCmd::SetListFilters {
                    include_hidden: ctx.state.show_hidden,
                    include_system: ctx.state.show_system,
                });
            }
            HitTarget::ToggleSystem => {
                ctx.state.show_system = !ctx.state.show_system;
                let v = ctx.state.show_system;
                check_saved(ctx, crate::config::update_config_field_atomic(|c| c.show_system = v));
                ctx.engine.send(WorkerCmd::SetListFilters {
                    include_hidden: ctx.state.show_hidden,
                    include_system: ctx.state.show_system,
                });
            }
            HitTarget::SettingsClose | HitTarget::PropertiesClose => {
                close_popup_animated(ctx);
            }
            HitTarget::PropertiesCopyPath => {
                if let Some(summary) = &ctx.state.property_summary {
                    let text = summary.paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\r\n");
                    if copy_text_to_clipboard(ctx.hwnd, &text) {
                        set_toast(ctx, "已复制完整路径");
                    }
                } else if let Some(pm) = &ctx.state.properties_modal {
                    let s = pm.path.to_string_lossy().into_owned();
                    if copy_text_to_clipboard(ctx.hwnd, &s) {
                        set_toast(ctx, "已复制完整路径");
                    }
                }
            }
            HitTarget::PropertiesTab(t,index) => {
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    pm.tab = t;
                    if motion_timer_ms(ctx.state.motion_level).is_none(){pm.tab_indicator.snap(index as f32,1.);}
                    else{pm.tab_indicator.set_target(index as f32,1.);}
                    if t==PropsTab::Sharing && (pm.sharing.request==0 || pm.sharing.result.is_some()){
                        ctx.engine.send(WorkerCmd::ReadShares{id:pm.sharing.begin(),path:pm.path.clone()});
                    }
                }
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
            }
            HitTarget::ShareDraft(level)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){
                    pm.sharing.draft=if level==0 {None} else {Some(level)};
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::SharePicker(index)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){
                    let page=&mut pm.sharing;
                    page.picker=Some(index);
                    page.adding=None;
                    page.draft=None;
                    if page.candidates.is_none(){ctx.engine.send(WorkerCmd::ShareCandidates(page.request,page.index));}
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::ShareAdd(index)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut() && pm.sharing.member(index).is_some(){
                    pm.sharing.adding=Some(index);
                    pm.sharing.draft=Some(crate::sharing::LEVELS[0].0);
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::ShareRemove=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){
                    pm.sharing.removing=true;
                    pm.sharing.draft=None;
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::ShareMemberApply(request,share,index,mask)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut()
                    && let Some(change)=pm.sharing.membership(request,share,index,mask){
                    ctx.engine.send(WorkerCmd::EditShare{id:pm.sharing.begin_edit(&change),path:pm.path.clone(),change});
                }
            }
            HitTarget::ShareList(list)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){
                    pm.sharing.picker=None;
                    pm.sharing.adding=None;
                    pm.sharing.removing=false;
                    pm.sharing.list=list;
                    pm.sharing.draft=None;
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::ShareChoose(index)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){
                    pm.sharing.choose(index);
                    ctx.state.share_controls=Default::default();
                }
            }
            HitTarget::ShareApply(request,share,rule,mask)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut()
                    && let Some(change)=pm.sharing.confirmed(request,share,rule,mask){
                    ctx.engine.send(WorkerCmd::EditShare{id:pm.sharing.begin(),path:pm.path.clone(),change});
                }
            }
            HitTarget::ShareRefresh=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut() {
                    ctx.engine.send(WorkerCmd::ReadShares{id:pm.sharing.begin(),path:pm.path.clone()});
                }
            }
            HitTarget::ShareNext(rule)=>{
                if let Some(pm)=ctx.state.properties_modal.as_mut(){pm.sharing.advance(rule);}
            }
            HitTarget::ShareCopy(permissions)=>{
                if let Some(entry)=ctx.state.properties_modal.as_ref().and_then(|pm|pm.sharing.current()){
                    let text=if permissions{entry.rules.join("\r\n")}else{entry.unc.clone()};
                    let ok=copy_text_to_clipboard(ctx.hwnd,&text);
                    set_toast(ctx,if !ok{"无法写入剪贴板"}else if permissions{"已复制共享权限列表"}else{"已复制网络路径"});
                }
            }
            HitTarget::ShareManage=>{
                if let Some(pm)=ctx.state.properties_modal.as_ref(){
                    let path=pm.sharing.current().map_or_else(||pm.path.clone(),|v|v.root.clone());
                    if !path.as_os_str().is_empty(){
                        ctx.engine.send(WorkerCmd::ShowProperties{path,owner_hwnd:ctx.hwnd.0 as isize,page:Some("共享".into())});
                    }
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
                let saved=ctx.state.save_directory_layout(|_|{});check_saved(ctx,saved);
                close_popup_animated(ctx);
            }
            HitTarget::SortDir(asc) => {
                ctx.state.sort_asc = asc;
                let saved=ctx.state.save_directory_layout(|_|{});check_saved(ctx,saved);
                ctx.state.resort_all_open_panes();
                close_popup_animated(ctx);
            }
            HitTarget::GroupByPick(g) => {
                ctx.state.group_by = g;
                ctx.state.collapsed_groups.clear();
                ctx.state.invalidate_layouts();
                let pane = ctx.state.current_tab().active_pane;
                ctx.state.current_tab_mut().pane_mut(pane).scroll_y = 0.0;
                close_popup_animated(ctx);
                let saved = ctx.state.save_directory_layout(|c| c.group_by = g); check_saved(ctx, saved);
            }
            HitTarget::GroupHeaderToggle(lbl) => {
                if let Some(key)=["文件夹","设备和驱动器","网络位置"].into_iter().find(|s|*s==lbl) {
                    ctx.state.device_folds.set(key,ctx.state.collapsed_groups.contains(&lbl),motion_timer_ms(ctx.state.motion_level).is_some());
                    kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                }
                if !ctx.state.collapsed_groups.remove(&lbl) {
                    ctx.state.collapsed_groups.insert(lbl);
                }
                ctx.state.invalidate_layouts();
                prune_filtered_tabs(ctx);
            }
            HitTarget::ColDivider { .. } | HitTarget::ExtraColDivider { .. } => {}
            HitTarget::OpenColumnChooser => {
                use crate::property_columns::catalog;
                ctx.state.closing_ctx_menu = false;
                ctx.state.open_popup(ActivePopup::ColumnChooserModal);
                ctx.state.col_chooser_search = Default::default();
                ctx.state.col_chooser_scroll_y = 0.;
                ctx.state.overscroll_col_chooser = shell_core::anim::OverscrollRubberBand::rest();
                ctx.state.input_focus = InputFocus::ColumnChooserSearch;
                ctx.state.col_generation = ctx.state.col_generation.wrapping_add(1);
                let selected = catalog::selected(ctx.state.visible_cols, &ctx.state.extra_columns, &ctx.state.column_order);
                ctx.state.col_chooser = catalog::chooser(selected, Vec::new(), true);
                ctx.engine.send(WorkerCmd::QueryColumnCatalog {
                    generation: ctx.state.col_generation,
                    dir: ctx.state.current_tab().active().current_path.clone(),
                });
            }
            HitTarget::ColumnCommand(command) => column_command(ctx, command),
            HitTarget::ToggleRecursiveFolderSizes => {
                let enabled = !ctx.state.recursive_folder_sizes;
                if check_saved(ctx, crate::config::update_config_field_atomic(|c| c.recursive_folder_sizes = enabled)) {
                    apply_recursive_sizes(ctx, enabled);
                    let msg = wm_reload_files_config_id();
                    if msg != 0 && ctx.state.active_popup!=ActivePopup::SettingsModal {
                        unsafe { let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)); }
                    }
                }
            }
            HitTarget::ResetColWidths => {
                ctx.state.col_widths = DetailsColumnWidths::default();
                ctx.state.extra_col_widths.clear();
                let widths = ctx.state.col_widths;
                close_popup_animated(ctx);
                let saved=ctx.state.save_directory_layout(|c| {
                    c.col_widths = widths;
                    c.extra_col_widths.clear();
                });
                if check_saved(ctx,saved) {
                    set_toast(ctx, "已重置所有列宽为默认值");
                }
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
                let value = ctx.state.visible_cols;
                let saved = ctx.state.save_directory_layout(|c| c.visible_cols = value); check_saved(ctx, saved);
                close_popup_animated(ctx);
            }
            HitTarget::RenameInput => {
                dismiss_edit_ctx_menu(ctx);
            }
            HitTarget::PreviewTextArea | HitTarget::ModalBody => {}
            HitTarget::ModalBackdrop => {
                close_popup_animated(ctx);
            }
            HitTarget::SidebarCtxAction(act) => {
                let target_path = if let ActivePopup::SidebarContextMenu { ref path, .. } = ctx.state.active_popup {
                    Some(path.clone())
                } else {
                    None
                };
                close_popup_animated(ctx);
                if let Some(tp) = target_path {
                    let file=ctx.state.quick.config.file(&tp);
                    match act {
                        "pin_quick"=>change_pin(ctx,tp,file),
                        "quick_top"=>move_pin(ctx,&tp,0),
                        "open" if file=>ctx.engine.send(WorkerCmd::OpenDefault{path:PathBuf::from(tp)}),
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
                if matches!(ctx.state.active_popup, ActivePopup::NewMenu { .. }) && !ctx.state.closing_ctx_menu {
                    close_popup_animated(ctx);
                } else {
                    reset_overlay(ctx);
                    ctx.state.active_popup = ActivePopup::NewMenu { x: 14, y: 114 };
                    ctx.state.closing_ctx_menu = false;
                    ctx.state.ctx_menu_anim.open_from(14.0, 114.0);
                    ctx.last_anim_tick = Some(Instant::now());
                    kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
                }
            }
            HitTarget::NewItem(kind) => {
                close_popup_animated(ctx);
                let pane = ctx.state.current_tab().active_pane;
                let dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                ctx.state.pending_auto_rename = kind != "folder";
                match kind {
                    "folder" => {
                        if !dir.is_absolute() || ctx.state.current_tab().active().search_active {
                            set_toast(ctx, "请在可写的文件夹中创建目录");
                            return;
                        }
                        ctx.engine.send(WorkerCmd::NewFolder {
                            tab_id: ctx.state.current_tab().id,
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
            HitTarget::CmdPaste => paste_files(ctx),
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
                    let shift_held = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                    let in_recycle = ctx.state.current_tab().active().current_path.eq_ignore_ascii_case("shell:RecycleBinFolder");
                    dispatch_delete_selected(ctx, paths, shift_held || in_recycle);
                }
            }
            HitTarget::CmdSelectAll => {
                let tf = ctx.state.tag_filter;
                let tags_snap = ctx.state.tags.clone();
                ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
                if !ctx.state.collapsed_groups.is_empty() { prune_filtered_tabs(ctx); }
            }
            HitTarget::CmdInvertSel => {
                let tf = ctx.state.tag_filter;
                let tags_snap = ctx.state.tags.clone();
                ctx.state.current_tab_mut().active_mut().invert_selection(tf, &tags_snap);
                if !ctx.state.collapsed_groups.is_empty() { prune_filtered_tabs(ctx); }
            }
            HitTarget::CmdClearSel => {
                ctx.state.current_tab_mut().active_mut().clear_selection();
                trigger_preview_for_primary(ctx);
            }
            HitTarget::MoreAction(act) => {
                if ctx.state.active_popup!=ActivePopup::None {close_popup_animated(ctx);}
                match act {
                    "devices"=>{
                        let pane=ctx.state.current_tab().active_pane;
                        let path="shell:Devices".to_owned();
                        ctx.state.current_tab_mut().active_mut().navigate_to(path.clone());
                        send_navigate(ctx,pane,path,None);
                    }
                    "gallery_next" | "gallery_prev" | "gallery_older" | "gallery_newer" | "gallery_all" => {
                        let tab=ctx.state.current_tab();
                        if let Some(i)=crate::state::gallery_page(&tab.active().current_path) {
                            let current=crate::state::gallery_month(&tab.active().current_path);
                            let months=&tab.active().gallery.months;
                            let (j,month)=match act {
                                "gallery_prev"=>(i.saturating_sub(1),current),
                                "gallery_next" if tab.active().gallery_more=>(i+1,current),
                                "gallery_all"=>(0,None),
                                "gallery_older"=>(0,months.iter().copied().find(|m|current.is_none_or(|c|*m<c))),
                                "gallery_newer"=>(0,months.iter().rev().copied().find(|m|current.is_some_and(|c|*m>c))),
                                _=>return,
                            };
                            let path=crate::state::gallery_path(j,month);
                            let pane=tab.active_pane;
                            ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                            send_navigate(ctx,pane,path,None);
                        }
                    }
                    "recent_reset" => {
                        if crate::config::update_views(|v|v.quick.hidden_recent.clear()){
                            ctx.state.quick.config.hidden_recent.clear();
                            let pane=ctx.state.current_tab().active_pane;
                            send_navigate(ctx,pane,"shell:Home".into(),None);
                        }else{set_toast(ctx,"无法保存主页设置");}
                    }
                    "details_pane" => dispatch_hit_target(ctx, HitTarget::BtnToggleDetails,0.,0.),
                    "preview_pane" => dispatch_hit_target(ctx, HitTarget::BtnTogglePreview,0.,0.),
                    "startup" => {
                        let value = (ctx.state.startup + 1) % 3;
                        ctx.state.startup = value;
                        check_saved(ctx, crate::config::update_config_field_atomic(|c| c.startup = value));
                        set_toast(ctx, ["启动时使用原有设置","启动时打开此电脑","启动时打开主页"][value as usize].to_owned());
                    }
                    "redo" => ctx.engine.send(WorkerCmd::RedoLast),
                    "undo" => ctx.engine.send(WorkerCmd::UndoLast),
                    "zip_check" if !ctx.zip_busy=>{
                        ctx.zip_busy=true;
                        ctx.engine.send(WorkerCmd::CheckZipEdits(true));
                    }
                    "zip_check"=>set_toast(ctx,"正在处理 ZIP 编辑…"),
                    "zip_copies"=>match crate::engine_worker::win::zip_external::root(){
                        Ok(root) if root.is_dir()=>open_files_window(ctx,root.to_string_lossy().into_owned()),
                        _=>set_toast(ctx,"还没有 ZIP 编辑副本"),
                    },
                    "portable_cancel" => {
                        if let Some(task) = ctx.state.menu_device.as_ref().and_then(|t| t.upgrade()) {
                            task.stop();
                            set_toast(ctx, "已请求取消，正在处理的项目可能仍会完成");
                        } else { set_toast(ctx, "设备操作已结束"); }
                    }
                    "cloud_cancel" => {
                        if let Some(task) = ctx.state.menu_cloud.as_ref().and_then(|t| t.upgrade()) {
                            task.cancel();
                            set_toast(ctx,"正在取消云文件操作…");
                        }else{set_toast(ctx,"云文件操作已结束");}
                    }
                    "transfer_reports" => show_transfer_reports(ctx),
                    "review_replacements" => ctx.engine.send(WorkerCmd::ReviewReplacements),
                    "cross_vol_backups" => {
                        ctx.state.cross_vol_confirm_discard_id = None;
                        ctx.state.cross_vol_page = 0;
                        ctx.state.open_popup(ActivePopup::CrossVolumeBackupsModal);
                        ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
                    }
                    "luma_settings" | "index_options" => {
                        let index=act=="index_options";
                        ctx.state.settings_tab=if index {crate::state::SettingsTab::Index} else {crate::state::SettingsTab::General};
                        ctx.state.settings_scroll_y=0.;
                        ctx.state.settings_indicator.snap(ctx.state.settings_tab as usize as f32,1.);
                        ctx.state.open_popup(ActivePopup::SettingsModal);
                        if index {refresh_index(ctx,false);}
                    }
                    "properties" => {
                        open_selection_properties(ctx);
                    }
                    "media_server" | "add_network" | "map_drive" | "disconnect_drive" => {
                        ctx.engine.send(WorkerCmd::OpenSystemTool { tool: act });
                    }
                    _ => {}
                }
            }
            HitTarget::EditCtxAction(act) => {
                close_popup_animated(ctx);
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
            HitTarget::FolderTemplatePick(index) => {
                let Some(&template) = FolderTemplate::CHOICES.get(index) else { return };
                let key = if ctx.state.active_popup == ActivePopup::SettingsModal {
                    let pane = ctx.state.current_tab().active();
                    if ctx.state.local_template(pane).is_none() { return; }
                    normalize_path_key(&pane.current_path)
                } else if let Some(pm) = ctx.state.properties_modal.as_ref() {
                    normalize_path_key(&pm.path.to_string_lossy())
                } else { return };
                if ctx.state.folder_templates.get(&key).copied() == template { return; }
                if !check_saved(ctx, crate::config::update_folder_template(&key, template)) { return; }
                if ctx.state.active_popup == ActivePopup::PropertiesModal {
                    let msg=wm_reload_files_config_id();
                    if msg!=0 { unsafe { let _=PostMessageW(Some(HWND_BROADCAST),msg,WPARAM(ctx.hwnd.0 as usize),LPARAM(0)); } }
                }
                tracing::debug!(target:"luma_files::template", ?template, "更新目录类别");
                let old = ctx.state.active_view();
                ctx.state.folder_view_overrides.remove(&key);
                ctx.state.layouts.dirs.remove(&key);ctx.state.layouts.current=None;
                if let Some(t) = template { ctx.state.folder_templates.insert(key, t); }
                else { ctx.state.folder_templates.remove(&key); }
                ctx.state.invalidate_layouts();
                if old != ctx.state.active_view() { ctx.state.trigger_view_anim(old); }
                if let Some(pm) = ctx.state.properties_modal.as_mut() {
                    pm.template_indicator.set_target(index as f32, 1.);
                }
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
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
                    close_popup_animated(ctx);
                    ctx.engine.send(WorkerCmd::ListOpenWith { path: p, no_association: false });
                }
            }
            HitTarget::BlankGroup(i) => {
                if matches!(ctx.state.active_popup, ActivePopup::BlankContextMenu { .. })
                    && ctx.state.active_ext_verbs.get(i).is_some_and(|e| !e.sub_items.is_empty()) {
                    change_submenu(ctx, Some(MenuChild::Blank(BlankSubmenu::Extension(i))));
                }
            }
            HitTarget::RightDragAction(act) => {
                let popup = match &ctx.state.active_popup {
                    ActivePopup::RightDragMenu { pane: _, dest_dir, dest_label, sources, default, allow_move, .. } => Some((
                        dest_dir.clone(), dest_label.clone(), sources.clone(), *default, *allow_move,
                    )),
                    _ => None,
                };
                let Some((dest_dir, dest_label, sources, default, allow_move)) = popup else {
                    close_popup_animated(ctx);
                    return;
                };
                let elapsed_ms = ctx.right_drag_started.take()
                    .map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                let count = sources.len();
                let request = ctx.state.ctx_menu_session_id;
                ctx.suppress_right_drag_cancel_log = true;
                close_popup_animated(ctx);
                ctx.suppress_right_drag_cancel_log = false;
                match act {
                    "cancel" => {
                        tracing::info!(
                            "drag_drop request={request} category=right_drag effect=cancelled count={count} allowed=copy,move,link elapsed_ms={elapsed_ms}"
                        );
                    }
                    "copy" => {
                        tracing::info!(
                            "drag_drop request={request} category=right_drag effect=copy count={count} allowed=copy,move,link elapsed_ms={elapsed_ms}"
                        );
                        if start_copy_or_move_effect(ctx, sources, PathBuf::from(dest_dir), DragEffect::Copy, "right_drag_copy") {
                            set_toast(ctx, format!("正在复制 {count} 个项目到 {dest_label}"));
                        }
                    }
                    "move" if allow_move => {
                        tracing::info!(
                            "drag_drop request={request} category=right_drag effect=move count={count} allowed=copy,move,link elapsed_ms={elapsed_ms}"
                        );
                        if start_copy_or_move_effect(ctx, sources, PathBuf::from(dest_dir), DragEffect::Move, "right_drag_move") {
                            set_toast(ctx, format!("正在移动 {count} 个项目到 {dest_label}"));
                        }
                    }
                    "link" => {
                        tracing::info!(
                            "drag_drop request={request} category=right_drag effect=link count={count} allowed=copy,move,link elapsed_ms={elapsed_ms}"
                        );
                        start_create_shortcuts(ctx, sources, PathBuf::from(dest_dir), "right_drag_link");
                    }
                    _ => {}
                }
                let _ = default;
            }
            HitTarget::BlankAction(act) => {
                let pane = ctx.state.current_tab().active_pane;
                if matches!(ctx.state.active_popup, ActivePopup::BlankContextMenu { .. })
                    && let Some(child) = BlankSubmenu::parent(act)
                {
                    change_submenu(ctx, Some(MenuChild::Blank(child)));
                    return;
                }
                if let Some(target) = ctx.state.menu_target_snapshot()
                    && (!target.matches_state(&ctx.state) || !target.files_match_disk())
                {
                    close_popup_animated(ctx);
                    set_toast(ctx, "菜单项目已失效，请刷新后重试");
                    return;
                }
                close_popup_animated(ctx);
                match act {
                    "undo" if ctx.state.last_undo_label.is_some() => ctx.engine.send(WorkerCmd::UndoLast),
                    "add_network" => ctx.engine.send(WorkerCmd::OpenSystemTool { tool: "add_network" }),
                    "recycle_properties" | "disk_management" | "sync_center" => ctx.engine.send(WorkerCmd::OpenSystemTool { tool: act }),
                    "computer_properties" => ctx.engine.send(WorkerCmd::OpenSystemTool { tool: "computer_properties" }),
                    "refresh" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        send_navigate(ctx, pane, cur, None );
                    }
                    "open_terminal" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        if let Err(error) = shell_core::suite_apps::open_terminal(std::path::Path::new(&cur)) {
                            set_toast(ctx, format!("无法打开终端 · {error}"));
                        }
                    }
                    "paste" => paste_files(ctx),
                    "paste_shortcut" => paste_shortcuts(ctx, "paste_shortcut"),
                    "select_all" => {
                        let tf = ctx.state.tag_filter;
                        let tags_snap = ctx.state.tags.clone();
                        ctx.state.current_tab_mut().active_mut().select_all(tf, &tags_snap);
                        if !ctx.state.collapsed_groups.is_empty() { prune_filtered_tabs(ctx); }
                    }
                    "invert_sel" => {
                        let tf = ctx.state.tag_filter;
                        let tags_snap = ctx.state.tags.clone();
                        ctx.state.current_tab_mut().active_mut().invert_selection(tf, &tags_snap);
                        if !ctx.state.collapsed_groups.is_empty() { prune_filtered_tabs(ctx); }
                    }
                    "properties" => {
                        let cur = ctx.state.current_tab().active().current_path.clone();
                        open_custom_properties(ctx, PathBuf::from(cur));
                    }
                    _ => {}
                }
            }
            HitTarget::PreviewOpen(path) => {
                if ctx.state.current_tab().active().primary_selected.as_deref().map(std::path::Path::new) == Some(path.as_path()) {
                    ctx.engine.send(WorkerCmd::OpenDefault { path });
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
            HitTarget::PreviewTransport=>{}
            HitTarget::PreviewQuickLook => {
                ctx.state.quick_look_hold_mode = false;
                ctx.state.open_popup(ActivePopup::QuickLookModal);
                refresh_registered_preview(ctx);
                let (ql_ox, ql_oy) = ctx.renderer.primary_icon_center.unwrap_or((ctx.width * 0.5, ctx.height * 0.5));
                                    ctx.state.trigger_modal_open(ql_ox, ql_oy);
                kick_motion_timer(ctx.hwnd, ctx.state.motion_level);
            }
            HitTarget::PreviewCopyText => {
                if let Some(txt) = ctx.state.copyable_preview_text()
                    && copy_text_to_clipboard(ctx.hwnd, &txt)
                {
                    set_toast(ctx, "已复制预览文本到剪贴板");
                } else if matches!(ctx.state.preview,PreviewContentUi::Table{..}){
                    set_toast(ctx,"无法整表复制，请选中单元格复制");
                }
            }
            HitTarget::PreviewSetTag(tag_opt) | HitTarget::CtxSetTag(tag_opt) => {
                let paths = selected_path_list(ctx);
                if !paths.is_empty() {
                    let path_strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    submit_tags(ctx, Some(tags::Change::Assign(path_strs, tag_opt)));
                }
                if matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. }) {
                    close_popup_animated(ctx);
                }
            }
            HitTarget::QuickLookClose => {
                close_popup_animated(ctx);
                ctx.state.quick_look_hold_mode = false;
            }
            HitTarget::OpenWith(action) => open_with_action(ctx, action),
            HitTarget::CrossVolRepair(id) => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.engine.send(WorkerCmd::ReconcileCrossVolume { id });
                ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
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
            HitTarget::CrossVolPage(page) => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.state.cross_vol_page = page;
            }
            HitTarget::CrossVolRefresh => {
                ctx.state.cross_vol_confirm_discard_id = None;
                ctx.engine.send(WorkerCmd::ListCrossVolumeBackups);
            }
            HitTarget::SheetAction(action)=>{
                use luma_ui::sheet_grid::Action;
                let PreviewContentUi::Table{rows,sheet_count,..}=&ctx.state.preview else{return};
                match action{
                    Action::Sheet(index)=>{
                        if u32::from(index)>=*sheet_count{return;}
                        let Some(path)=ctx.state.current_tab().active().primary_selected.clone() else{return};
                        ctx.engine.registered.cancel();
                        ctx.state.advance_preview();
                        ctx.state.sheet_cursor.apply(action);
                        ctx.engine.send(WorkerCmd::PreviewFile{epoch:ctx.state.preview_epoch.clone(),archive_folder:false,req_gen:ctx.state.preview_gen,path:path.into(),max_edge:1440,pdf_page:index});
                    }
                    Action::Copy=>{
                        let value=rows.selected(ctx.state.sheet_cursor.selected).map(str::to_owned).or_else(||ctx.state.copyable_preview_text());
                        let ok=value.as_deref().is_some_and(|text|copy_text_to_clipboard(ctx.hwnd,text));
                        set_toast(ctx,if ok{"已复制工作表内容"}else if value.is_none(){"表格范围过大，请选中单元格复制"}else{"无法复制，请重试"});
                    }
                    _=>{
                        ctx.state.sheet_cursor.apply(action);
                        ctx.state.preview_focused=true;
                    }
                }
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                repaint(ctx.hwnd);
            }
            HitTarget::PdfStep(delta) => {
                if let Some(sel) = ctx.state.current_tab().active().primary_selected.clone() {
                    let PreviewContentUi::Image { pdf_page_count: Some(count), .. } = &ctx.state.preview else {return};
                    let Some(next)=luma_ui::document::next_page(ctx.state.preview_pdf_page,*count,delta) else {return};
                    let restored = matches!(ctx.state.preview, PreviewContentUi::Image{pdf_page,..} if pdf_page == next);
                    ctx.state.preview_pdf_page = next;
                    ctx.state.advance_preview();
                    if restored { return; }
                    let pg = ctx.state.preview_gen;
                    ctx.engine.send(WorkerCmd::PreviewFile {
                        epoch: ctx.state.preview_epoch.clone(),
                        archive_folder: false,
                        req_gen: pg,
                        path: PathBuf::from(sel),
                        max_edge: 1440,
                        pdf_page: next,
                    });
                }
            }
            HitTarget::ScrollbarTrack { .. } | HitTarget::SidebarScrollbarTrack { .. } => {}
            HitTarget::IndexRefresh(start) => refresh_index(ctx,start),
            HitTarget::TextAction(action) => text_action(ctx,action),
            HitTarget::SettingsPickTab(t) => {
                if t==crate::state::SettingsTab::Index {refresh_index(ctx,false);}
                ctx.state.preferences=Default::default();
                ctx.state.settings_tab = t;
                ctx.state.settings_indicator.set_target(t as usize as f32,1.);
                kick_motion_timer(ctx.hwnd,ctx.state.motion_level);
                ctx.state.settings_scroll_y = 0.0;
            }
            HitTarget::SettingsPickCtxScope(sc) => {
                ctx.state.ctx_scope_tab = sc;
                ctx.state.settings_scroll_y = 0.0;
            }
            HitTarget::CtxCfgToggle(key) => {
                if key == "load_shell_extensions" { crate::shell_ext::invalidate_live_context_menu_cache(); }
                persist_menu(ctx, |cfg| match key {
                    "load_shell_extensions" => cfg.load_shell_extensions = !cfg.load_shell_extensions,
                    "open_with" => cfg.show_open_with = !cfg.show_open_with,
                    "open_new_tab" => cfg.show_new_tab = !cfg.show_new_tab,
                    "copy_path" => cfg.show_copy_path = !cfg.show_copy_path,
                    "zip" => cfg.show_zip = !cfg.show_zip,
                    "sendto" => cfg.show_sendto = !cfg.show_sendto,
                    "tags_row" => cfg.show_tags_row = !cfg.show_tags_row,
                    _ => {}
                });
            }
            HitTarget::CtxCfgMove(key, delta) => persist_menu(ctx, |cfg| cfg.move_item(key, delta)),
            HitTarget::CtxCfgToggleExt(opt) => persist_menu(ctx, |cfg| {
                let disabled = &mut cfg.disabled_shell_ext_ids;
                if disabled.iter().any(|id| opt.matches(id)) {
                    disabled.retain(|id| !opt.matches(id));
                } else {
                    disabled.push(opt.id());
                }
            }),
            HitTarget::CtxCfgRescanExt => {
                crate::shell_ext::invalidate_live_context_menu_cache();
                ctx.state.shell_ext_catalog = scan_menu_catalog();
                let n = ctx.state.shell_ext_catalog.all_extensions().len();
                set_toast(ctx, format!("已扫描到 {n} 项系统 Shell 扩展"));
            }
            HitTarget::CtxRunShellExt(cmd) => {
                match ctx.state.active_popup {
                    ActivePopup::ContextMenu { .. } => {
                        let owner = ctx.hwnd.0 as isize;
                        let outcome = ctx.pending_menu.as_ref().map_or(Err("菜单项目已失效，请刷新后重试"), |req| {
                            if !req.valid(&ctx.state) || !ctx.state.menu_has_command(&cmd) {
                                return Err("菜单项目已失效，请刷新后重试");
                            }
                            let extended = req.extended_verbs;
                            crate::shell_ext::execute_for_selection(&cmd, &req.paths, &req.dirs, extended, move |code| unsafe {
                                let _ = PostMessageW(Some(HWND(owner as _)), WM_PRINT_FAILURE, WPARAM(code as usize), LPARAM(0));
                            })
                        });
                        close_popup_animated(ctx);
                        if let Err(reason) = outcome { set_toast(ctx, reason); }
                    }
                    ActivePopup::BlankContextMenu { pane, submenu, .. } if !ctx.state.closing_ctx_menu => {
                        let allowed = ctx.state.active_ext_verbs.iter().enumerate().any(|(i,e)| {
                            if e.sub_items.is_empty() { e.command == cmd } else {
                                ctx.state.submenu_anim.opening && submenu == Some(BlankSubmenu::Extension(i))
                                    && e.sub_items.iter().any(|s| s.command == cmd)
                            }
                        });
                        let target = ctx.state.current_tab().pane(pane).current_path.clone();
                        close_popup_animated(ctx);
                        if allowed && ctx.state.background_supports_extensions(pane) && !cmd.starts_with("shellex:") {
                            crate::shell_ext::execute_shell_ext(&cmd, &target);
                        }
                    }
                    _ => {}
                }
            }
            HitTarget::CtxRunSendTo(idx) => {
                close_popup_animated(ctx);
                if let Some(entry) = ctx.state.shell_ext_catalog.send_to.get(idx).cloned()
                    && let Some(sel) = ctx.state.current_tab().active().primary_selected.clone()
                {
                    crate::shell_ext::execute_send_to(&entry.target_path, std::path::Path::new(&sel));
                }
            }
            HitTarget::CtxAction(act) => {
                if let ActivePopup::TabContextMenu { tab_idx, .. } = ctx.state.active_popup {
                    close_popup_animated(ctx);
                    match act {
                        "tab_dup" => {
                            if let Some(t) = ctx.state.tabs.get(tab_idx) {
                                let (left,right) = (t.left.current_path.clone(), t.right.current_path.clone());
                                ctx.state.insert_tab_at(tab_idx + 1, left, right, t.dual_pane, t.active_pane);
                                load_new_tab(ctx);
                            }
                        }
                        "tab_close" => dispatch_hit_target(ctx, HitTarget::CloseTab(tab_idx), 0., 0.),
                        "tab_close_others" | "tab_close_right" if tab_idx < ctx.state.tabs.len() => {
                            cancel_size_requests(ctx);
                            for i in (0..ctx.state.tabs.len()).rev() {
                                if i > tab_idx || (i < tab_idx && act == "tab_close_others") {
                                    close_file_tab(ctx, i);
                                }
                            }
                            sync_tab_controls(ctx);
                        }
                        "tab_new_win" => {
                            if let Some(t) = ctx.state.tabs.get(tab_idx) {
                                let path = t.active().current_path.clone();
                                open_files_window(ctx, path);
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                if matches!(ctx.state.active_popup, ActivePopup::ContextMenu { .. })
                    && let Some(child) = FileCtxSubmenu::hover(act)
                {
                    change_submenu(ctx, Some(MenuChild::File(child)));
                    sync_floating_ctx_menu(ctx);
                    return;
                }
                if let Some(target) = ctx.state.menu_target_snapshot()
                    && (!target.matches_state(&ctx.state) || !target.files_match_disk())
                {
                    close_popup_animated(ctx);
                    set_toast(ctx, "菜单项目已失效，请刷新后重试");
                    return;
                }
                close_popup_animated(ctx);
                let pane = ctx.state.current_tab().active_pane;
                let paths = selected_path_list(ctx);
                let sel_opt = ctx.state.current_tab().active().primary_selected.clone();
                match act {
                    "device_copy" if ctx.state.current_tab().dual_pane=>{
                        let tab=ctx.state.current_tab();
                        let other=if tab.active_pane==PaneId::Left{PaneId::Right}else{PaneId::Left};
                        let dest=PathBuf::from(&tab.pane(other).current_path);
                        start_copy_or_move(ctx,paths,dest,false);
                    }
                    "device_delete"=>dispatch_delete_selected(ctx,paths,true),
                    "folder_sharing" if paths.len()==1 => ctx.engine.send(WorkerCmd::ShowProperties{path:paths[0].clone(),owner_hwnd:ctx.hwnd.0 as isize,page:Some("共享".into())}),
                    "cloud_keep_tree" | "cloud_release_tree" if paths.len() == 1 => {
                        use crate::cloud::{Action, Task};
                        if ctx.state.cloud_task.0.upgrade().is_some() {
                            set_toast(ctx, "本窗口已有云文件操作，可从「更多」取消");
                            return;
                        }
                        let action = if act == "cloud_keep_tree" { Action::KeepTree } else { Action::ReleaseTree };
                        let task = Task::new(action, 1);
                        ctx.state.cloud_task.0 = std::sync::Arc::downgrade(&task);
                        start_transfer_progress(ctx.hwnd);
                        let events = ctx.engine.event_handle();
                        let tab = ctx.state.current_tab().id;
                        let path = paths[0].clone();
                        if std::thread::Builder::new().name("luma-cloud-check".into()).spawn(move || {
                            events.send(match crate::cloud::prepare_folder(&path, &task) {
                                Ok(()) => WorkerEvent::CloudFolderReady { tab, pane, path, task },
                                Err(message) => WorkerEvent::Toast(message.into()),
                            });
                        }).is_err() { set_toast(ctx, "无法启动文件夹核对"); }
                    }
                    "cloud_keep"|"cloud_release"|"cloud_download" if !paths.is_empty() => {
                        use crate::cloud::{Action,Task};
                        if ctx.state.cloud_task.0.upgrade().is_some(){
                            set_toast(ctx,"本窗口已有云文件操作，可从「更多」取消");
                        }else{
                            let action=match act{"cloud_keep"=>Action::Keep,"cloud_release"=>Action::Release,_=>Action::Download};
                            let task=Task::new(action,paths.len());
                            ctx.state.cloud_task.0=std::sync::Arc::downgrade(&task);
                            task.submit();
                            start_transfer_progress(ctx.hwnd);
                            set_toast(ctx,format!("{} · {} 项，可从底栏取消",action.label(),paths.len()));
                            ctx.engine.send(WorkerCmd::CloudAction { task, paths });
                        }
                    }
                    "image_mount"|"image_unmount"|"drive_eject"|"drive_format" if paths.len()==1 => {
                        ctx.engine.send(WorkerCmd::DeviceAction{action:act,path:paths[0].clone(),owner:ctx.hwnd.0 as isize});
                    }
                    "gallery_add" | "gallery_remove" | "recent_hide" if paths.len()==1 => {
                        let path=paths[0].to_string_lossy().to_string();
                        let key=normalize_path_key(&path);
                        let gallery = act != "recent_hide";
                        let add = act == "gallery_add";
                        let mut changed = false;
                        let mut quick=ctx.state.quick.config.clone();
                        if !crate::config::update_views(|v|{
                            if gallery {
                                changed = v.quick.set_gallery_root(path, add);
                            }else if !v.quick.hidden_recent.contains(&key) {v.quick.hidden_recent.push(key);}
                            quick=v.quick.clone();
                        }){set_toast(ctx,"无法保存设置");return;}
                        ctx.state.quick.config=quick;
                        if gallery {
                            if changed { crate::engine_worker::win::invalidate_gallery(); }
                            set_toast(ctx, match (add, changed) {
                                (true, true) => "已添加图库来源",
                                (true, false) => "该文件夹已在图库来源中",
                                (false, true) => "已移除自定义来源，图片库仍保留",
                                (false, false) => "该文件夹已从自定义来源移除",
                            });
                        }
                        else {let pane=ctx.state.current_tab().active_pane;send_navigate(ctx,pane,"shell:Home".into(),None);}
                    }
                    "drive_properties" | "bitlocker" | "optimize" => {
                        if paths.len() != 1 || !paths[0].to_str().is_some_and(crate::shell_ext::is_drive_root) {
                            set_toast(ctx, "请重新选择一个驱动器");
                            return;
                        }
                        if act == "drive_properties" {
                            ctx.engine.send(WorkerCmd::ShowProperties { path: paths[0].clone(), owner_hwnd: ctx.hwnd.0 as isize, page: None });
                        } else {
                            ctx.engine.send(WorkerCmd::OpenSystemTool { tool: act });
                        }
                    }
                    "open_drives" | "open_drive_windows" => {
                        if paths.is_empty() || !paths.iter().all(|path| path.to_str().is_some_and(crate::shell_ext::is_drive_root)) {
                            set_toast(ctx, "所选驱动器已变化，请重新选择");
                            return;
                        }
                        if act == "open_drive_windows" {
                            let result = std::env::current_exe().and_then(|exe| {
                                for path in paths {
                                    std::process::Command::new(&exe).arg(path).spawn()?;
                                }
                                Ok(())
                            });
                            if let Err(err) = result { set_toast(ctx, format!("无法打开新窗口 · {err}")); }
                        } else {
                            for path in paths {
                                let dir = path.to_string_lossy().into_owned();
                                ctx.state.add_tab(dir.clone());
                                send_navigate(ctx, PaneId::Left, dir, None);
                            }
                            ensure_active_tab_visible(ctx);
                        }
                    }
                    "open" => {
                        let on_printer = ctx.state.current_tab().pane(pane).current_path.eq_ignore_ascii_case("shell:PrintersFolder");
                        if on_printer {
                            if let Some(sel) = sel_opt {
                                let label = PathBuf::from(&sel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "打印机".into());
                                set_toast(ctx, format!("将文件拖到「{label}」即可打印"));
                            }
                        } else if let Some(sel) = sel_opt {
                            let pb = PathBuf::from(&sel);
                            let row_is_dir = ctx
                                .state
                                .current_tab()
                                .pane(pane)
                                .entries
                                .iter()
                                .find(|r| r.full_path.to_string_lossy() == sel)
                                .is_some_and(|r| r.is_dir);
                            if row_is_dir || pb.is_dir() {
                                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(sel.clone());
                                send_navigate(ctx, pane, sel, None );
                            } else if crate::state::is_supported_archive_path(&pb) {
                                let virt = crate::state::format_archive_virtual_path(&sel, "");
                                ctx.state.current_tab_mut().pane_mut(pane).navigate_to(virt.clone());
                                send_navigate(ctx, pane, virt, None);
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
                    "restore_recycle" => {
                        let paths: Vec<PathBuf> = ctx
                            .state
                            .current_tab()
                            .active()
                            .selected_paths
                            .iter()
                            .map(PathBuf::from)
                            .collect();
                        if !paths.is_empty() {
                            ctx.engine.send(WorkerCmd::RestoreRecycleItems { targets: paths });
                        }
                    }
                    "empty_recycle_here" => {
                        ctx.engine.send(WorkerCmd::EmptyRecycleBin {
                            owner_hwnd: ctx.hwnd.0 as isize,
                            root: None,
                        });
                    }
                    "search_location" => {
                        if let Some(sel) = sel_opt
                            && let Some(parent) = PathBuf::from(&sel).parent().filter(|p| p.is_absolute())
                        {
                            let path = parent.to_string_lossy().into_owned();
                            unsafe { let _ = KillTimer(Some(ctx.hwnd), TIMER_SEARCH_DEBOUNCE); }
                            ctx.state.search_input.set_all("", false);
                            ctx.state.current_tab_mut().pane_mut(pane).navigate_to(path.clone());
                            send_navigate(ctx, pane, path, Some(sel));
                        }
                    }
                    "open_in_terminal" => {
                        if let Some(sel) = sel_opt {
                            if let Err(error) = shell_core::suite_apps::open_terminal(std::path::Path::new(&sel)) {
                                set_toast(ctx, format!("无法打开终端 · {error}"));
                            }
                        }
                    }
                    "new_window" => {
                        if let Some(sel) = sel_opt {
                            open_files_window(ctx, sel);
                        }
                    }
                    "set_wallpaper" => {
                        if let Some(sel) = sel_opt {
                            use windows::Win32::UI::WindowsAndMessaging::{
                                SystemParametersInfoW, SPI_SETDESKWALLPAPER,
                                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                            };
                            let w: Vec<u16> = sel.encode_utf16().chain(std::iter::once(0)).collect();
                            let ok = unsafe {
                                SystemParametersInfoW(
                                    SPI_SETDESKWALLPAPER,
                                    0,
                                    Some(w.as_ptr() as *mut _),
                                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(3),
                                )
                            }
                            .is_ok();
                            tracing::info!(action = "set_wallpaper", ok, "menu action");
                            if ok {
                                set_toast(ctx, "已设置为桌面背景");
                            } else {
                                set_toast(ctx, "无法设置桌面背景，请检查图片格式");
                            }
                        }
                    }
                    "unzip_merge"|"unzip_other" if paths.len()==1=>{
                        let archive=paths[0].clone();
                        let tab=ctx.state.current_tab();
                        let dest_dir=if act=="unzip_other" && tab.dual_pane {
                            let other=if tab.active_pane==PaneId::Left{PaneId::Right}else{PaneId::Left};
                            PathBuf::from(&tab.pane(other).current_path)
                        }else if act=="unzip_merge" {
                            let Some(parent)=archive.parent() else{return};parent.to_owned()
                        }else{return};
                        if !dest_dir.is_absolute(){set_toast(ctx,"请先在目标窗格打开文件夹");return;}
                        ctx.engine.send(WorkerCmd::ZipMerge{archive,dest_dir});
                        set_toast(ctx,"正在解压，重名时将询问处理方式…");
                    }
                    "unzip_here" => {
                        if let Some(sel) = sel_opt {
                            let cur = ctx.state.current_tab().active().current_path.clone();
                            let archive = PathBuf::from(&sel);
                            let base_dir = archive.parent().map(PathBuf::from).unwrap_or_else(||PathBuf::from(&cur));
                            let dest_dir = crate::pick_non_conflicting_extract_dir(&base_dir, &archive);
                            let folder_label = dest_dir
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "解压文件".to_string());
                            ctx.engine.send(WorkerCmd::ZipExtract { archive, dest_dir });
                            set_toast(ctx, format!("正在安全提取到「{folder_label}」…"));
                        }
                    }
                    "run_as_admin" | "run_as_user" => {
                        if let Some(sel) = sel_opt {
                            use windows::Win32::UI::Shell::ShellExecuteW;
                            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                            let verb = if act == "run_as_user" {
                                windows::core::w!("runasuser")
                            } else {
                                windows::core::w!("runas")
                            };
                            let target_w = HSTRING::from(sel.as_str());
                            let result = unsafe {
                                ShellExecuteW(
                                    None,
                                    verb,
                                    &target_w,
                                    None,
                                    None,
                                    SW_SHOWNORMAL,
                                )
                            };
                            let ok = result.0 as isize > 32;
                            tracing::info!(action = act, ok, "menu action");
                            if !ok {
                                set_toast(ctx, "无法启动程序，请检查文件或权限");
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
                    "pin_quick" => if let Some(path)=paths.first() {
                        let file=!ctx.state.ctx_menu_primary_is_dir;
                        change_pin(ctx,path.to_string_lossy().into_owned(),file);
                    },
                    "set_alias" => start_inline_alias(ctx),
                    "tar_create" | "seven_create" | "seven_fast" | "seven_ultra" => {
                        use file_engine::archive::PackFormat;
                        let format = match act {
                            "tar_create" => PackFormat::Tar,
                            "seven_fast" => PackFormat::SevenZipFast,
                            "seven_ultra" => PackFormat::SevenZipUltra,
                            _ => PackFormat::SevenZip,
                        };
                        ctx.engine.send(WorkerCmd::Pack { sources: paths, format });
                    }
                    "zip" => {
                        if !paths.is_empty() {
                            let base_dir = PathBuf::from(&ctx.state.current_tab().active().current_path);
                            let dest = crate::pick_non_conflicting_zip_path(&base_dir, "归档");
                            ctx.engine.send(WorkerCmd::ZipCreate { sources: paths, dest_zip: dest });
                        }
                    }
                    "delete" => {
                        if !paths.is_empty() {
                            let shift_held = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                            let in_recycle = ctx.state.current_tab().active().current_path.eq_ignore_ascii_case("shell:RecycleBinFolder");
                            dispatch_delete_selected(ctx, paths, shift_held || in_recycle);
                        }
                    }
                    "delete_permanent" => {
                        if !paths.is_empty() {
                            dispatch_delete_selected(ctx, paths, true);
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
                        open_selection_properties(ctx);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Returns true when a CLI shell path is an unhandled Windows virtual namespace CLSID
/// (e.g. Control Panel `::{26EE0668-...}`, `shell:::{21EC2020-...}`, `shell:ControlPanelFolder`)
/// that must be forwarded to native `explorer.exe` instead of opening inside `luma-files`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn should_forward_to_native_explorer(normalized_path: &str) -> bool {
    let low = normalized_path.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    if low == "shell:thispc"
        || low == "shell:recyclebinfolder"
        || low == "shell:recyclebin"
        || low == "shell:networkplacesfolder"
        || low == "shell:wsl"
        || low == "shell:printersfolder"
        || low == "shell:quickaccess"
        || low == "shell:home"
        || low == "shell:mycomputerfolder"
    {
        return false;
    }
    low.starts_with("::{")
        || low.starts_with("shell:::{")
        || low == "shell:controlpanelfolder"
        || low.contains("::{26ee0668-a00a-44d7-9371-beb064c98683}")
        || low.contains("::{21ec2020-3aea-1069-a2dd-08002b30309d}")
}

/// Strips surrounding quotes/whitespace from a CLI path argument and normalizes
/// shell namespace URIs and Windows drive roots (`C:"`, `C:`, `c:/` -> `C:\`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn normalize_cli_shell_path(raw: String) -> String {
    let cleaned = raw.trim().trim_matches('"').trim();
    let low = cleaned.to_ascii_lowercase();
    if low == "shell:recyclebin"
        || low == "shell:recyclebinfolder"
        || low.contains("645ff040-5081-101b-9f08-00aa002f954e")
    {
        return "shell:RecycleBinFolder".to_string();
    }
    if low == "shell:mycomputerfolder"
        || low == "shell:thispc"
        || low.contains("20d04fe0-3aea-1069-a2d8-08002b30309d")
    {
        return "shell:ThisPc".to_string();
    }
    let bytes = cleaned.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
    }
    if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
    }
    cleaned.to_string()
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_initial_args_from<I>(
    iter: I,
    fallback_dir: String,
) -> (String, Option<String>, Option<(i32, i32)>, Option<String>)
where
    I: IntoIterator<Item = String>,
{
    let mut args = iter.into_iter();
    let mut open_path = None;
    let mut select_file = None;
    let mut init_pos: Option<(i32, i32)> = None;
    let mut dual_right: Option<String> = None;
    while let Some(arg) = args.next() {
        if arg == "--open" {
            open_path = args.next().map(normalize_cli_shell_path);
        } else if arg == "--pos" {
            if let Some(v) = args.next()
                && let Some((xs, ys)) = v.split_once(',')
                && let (Ok(px), Ok(py)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>())
            {
                init_pos = Some((px, py));
            }
        } else if arg == "--dual" {
            dual_right = args.next().map(normalize_cli_shell_path);
        } else if arg == "--select" {
            if let Some(raw_p) = args.next() {
                let p = raw_p.trim().trim_matches('"').trim().to_string();
                let pb = std::path::PathBuf::from(&p);
                if let Some(parent) = pb.parent() {
                    let parent_s = parent.to_string_lossy().into_owned();
                    if !parent_s.is_empty() {
                        open_path = Some(normalize_cli_shell_path(parent_s));
                    }
                }
                select_file = Some(p);
            }
        } else if !arg.starts_with("--") && open_path.is_none() {
            open_path = Some(normalize_cli_shell_path(arg));
        }
    }
    let default_dir = open_path.unwrap_or(fallback_dir);
    (default_dir, select_file, init_pos, dual_right)
}

#[cfg(test)]
mod tests {
    #[test]
    fn alt_p_preview_is_single_shot_and_respects_text_and_modals() {
        use super::{preview_shortcut as key, state::InputFocus::*};
        assert_eq!(key(0x50, true, false, false, None, false, false), Some(true));
        assert_eq!(key(0x50, true, false, true, None, false, false), Some(false));
        for input in [AddressBar, SearchBox, InlineRename, ColumnChooserSearch] {
            assert!(key(0x50, true, false, false, input, false, false).is_none());
        }
        for (vk,alt,other,ime,popup) in [(0x50,false,false,false,false),(0x50,true,true,false,false),
            (0x50,true,false,true,false),(0x50,true,false,false,true),(0x44,true,false,false,false)] {
            assert!(key(vk,alt,other,false,None,ime,popup).is_none());
        }
        for open in [false,true] {
            let cfg = crate::config::LumaFilesConfig { preview_open:open, ..Default::default() };
            let data = serde_json::to_vec(&cfg).unwrap();
            assert_eq!(serde_json::from_slice::<crate::config::LumaFilesConfig>(&data).unwrap().preview_open,open);
        }
    }

    #[test]
    fn forwards_control_panel_and_clsid_uuids_but_keeps_native_luma_files_views() {
        assert!(super::should_forward_to_native_explorer("::{26EE0668-A00A-44D7-9371-BEB064C98683}"));
        assert!(super::should_forward_to_native_explorer("shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}\0"));
        assert!(super::should_forward_to_native_explorer("::{21EC2020-3AEA-1069-A2DD-08002B30309D}"));
        assert!(super::should_forward_to_native_explorer("shell:ControlPanelFolder"));
        assert!(!super::should_forward_to_native_explorer("shell:ThisPc"));
        assert!(!super::should_forward_to_native_explorer("shell:RecycleBinFolder"));
        assert!(!super::should_forward_to_native_explorer("shell:NetworkPlacesFolder"));
        assert!(!super::should_forward_to_native_explorer(r"C:\Users\Demo"));
    }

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
        use luma_ui::file_menu::{FileMenu, FileRow, PopupOriginAnim};
        let mut anim = PopupOriginAnim::closed();
        anim.open_from(0., 0.);
        anim.progress.snap(1.);
        let menu = FileMenu {
            rows: (0..14).map(|_| FileRow::default()).collect(),
            children: vec!["测试".to_string(); 5],
            ..Default::default()
        };
        let at = |p| menu.on_screen([0, 0, 1920, 1040], 96, p, None, 0., 0., &anim, &anim, 0);
        let start = at((200, 200));
        assert_eq!((start.x, start.y, start.left), (200, 200, false));
        let end = at((1850, 900));
        assert!(end.left);
        assert!(end.x >= 8 && end.y + end.height.ceil() as i32 <= 1032);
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
        use crate::state::DragEffect;
        assert_eq!(drag_effect(false, false, false, true), DragEffect::Move);
        assert_eq!(drag_effect(false, false, false, false), DragEffect::Copy);
        assert_eq!(drag_effect(true, false, false, true), DragEffect::Copy);
        assert_eq!(drag_effect(false, true, false, false), DragEffect::Move);
        assert_eq!(drag_effect(false, false, true, true), DragEffect::Link);
        assert_eq!(drag_effect(true, true, false, true), DragEffect::Link);
        assert_eq!(
            format_drag_capsule_feedback_effect(2, DragEffect::Link, Some("目标")),
            (true, "创建快捷方式 2 项 → 目标".to_string())
        );
        assert_eq!(
            format_drag_capsule_feedback_effect(1, DragEffect::Move, None),
            (false, "移动 1 项".to_string())
        );
    }
    #[test]
    fn normalize_cli_shell_path_strips_quotes_and_fixes_drive_roots() {
        assert_eq!(normalize_cli_shell_path(r#"C:""#.to_string()), r"C:\");
        assert_eq!(normalize_cli_shell_path("C:".to_string()), r"C:\");
        assert_eq!(normalize_cli_shell_path("d:".to_string()), r"D:\");
        assert_eq!(normalize_cli_shell_path(r#""e:""#.to_string()), r"E:\");
        assert_eq!(normalize_cli_shell_path("f:/".to_string()), r"F:\");
        assert_eq!(normalize_cli_shell_path(r#""C:\Users\Demo""#.to_string()), r"C:\Users\Demo");
        assert_eq!(
            normalize_cli_shell_path(r#""shell:RecycleBinFolder""#.to_string()),
            "shell:RecycleBinFolder"
        );
        assert_eq!(
            normalize_cli_shell_path("  shell:ThisPc  ".to_string()),
            "shell:ThisPc"
        );
    }

    #[test]
    fn parse_initial_args_handles_quoted_drive_root_and_flags() {
        let (dir, sel, pos, dual) = parse_initial_args_from(
            vec![
                "--open".to_string(),
                r#"C:""#.to_string(),
                "--dual".to_string(),
                r#""d:""#.to_string(),
                "--pos".to_string(),
                "120,240".to_string(),
            ],
            r"C:\Users\Fallback".to_string(),
        );
        assert_eq!(dir, r"C:\");
        assert_eq!(sel, None);
        assert_eq!(pos, Some((120, 240)));
        assert_eq!(dual, Some(r"D:\".to_string()));

        let (dir2, _, _, _) = parse_initial_args_from(
            vec![r#"e:""#.to_string()],
            r"C:\Users\Fallback".to_string(),
        );
        assert_eq!(dir2, r"E:\");
    }

    #[test]
    fn drag_capsule_stays_on_the_physical_hotspot_during_feedback_changes() {
        for dpi in [96, 120, 144, 168, 192, 216] {
            let scale = dpi as f32 / 96.;
            let cursor = (-319, 708);
            for label in ["复制 1 项", "移动 12 项 → 文件夹", "松开以合并到目标窗口 → 一个很长的目标窗口标题"] {
                for angle in [0., 0.244, -0.244] {
                    let ((x, y), _, view) = luma_ui::drag_capsule::Capsule::overlay(
                        cursor, (-1920, 0, 0, 1040), dpi, label, angle,
                    );
                    assert_eq!(cursor, (x + (view.pin.0 * scale).round() as i32, y + (view.pin.1 * scale).round() as i32));
                }
            }
        }
    }

    #[test]
    fn merge_tab_payload_json_roundtrip_preserves_all_fields() {
        let payload = MergeTabPayload {
            receipt: None,
            panes:None,
            left_path: r"C:\Users\Demo\Documents".to_string(),
            right_path: r"D:\Projects\Luma".to_string(),
            dual_pane: true,
            active_pane: crate::state::PaneId::Right,
            view_mode: crate::state::ViewStyle::LargeIcons,
            sort_col: crate::state::SortField::Modified,
            sort_asc: false,
            insert_ratio_x: Some(0.375),
        };
        let json = serde_json::to_string(&payload).expect("serialize MergeTabPayload");
        let decoded: MergeTabPayload =
            serde_json::from_str(&json).expect("deserialize MergeTabPayload");
        assert_eq!(decoded, payload);

        // Optional insert_ratio_x defaults to None when omitted
        let minimal_json = r#"{"left_path":"C:\\","right_path":"C:\\","dual_pane":false,"active_pane":"Left","view_mode":"Details","sort_col":"Name","sort_asc":true}"#;
        let decoded_min: MergeTabPayload =
            serde_json::from_str(minimal_json).expect("deserialize without insert_ratio_x");
        assert_eq!(decoded_min.insert_ratio_x, None);
        assert_eq!(decoded_min.active_pane, crate::state::PaneId::Left);
        assert_eq!(decoded_min.view_mode, crate::state::ViewStyle::Details);
        assert_eq!(decoded_min.sort_col, crate::state::SortField::Name);
        assert!(decoded_min.sort_asc);
    }

    #[test]
    fn merge_tab_drop_index_and_tab_bar_strip_calculations() {
        // None or non-finite ratio appends to end
        assert_eq!(compute_merge_tab_insert_index(3, None), 3);
        assert_eq!(compute_merge_tab_insert_index(3, Some(f32::NAN)), 3);
        assert_eq!(compute_merge_tab_insert_index(0, Some(0.5)), 0);

        // Ratio clamps cleanly to [0, tab_count]
        assert_eq!(compute_merge_tab_insert_index(4, Some(-0.2)), 0);
        assert_eq!(compute_merge_tab_insert_index(4, Some(0.0)), 0);
        assert_eq!(compute_merge_tab_insert_index(4, Some(0.25)), 1);
        assert_eq!(compute_merge_tab_insert_index(4, Some(0.5)), 2);
        assert_eq!(compute_merge_tab_insert_index(4, Some(0.75)), 3);
        assert_eq!(compute_merge_tab_insert_index(4, Some(1.0)), 4);
        assert_eq!(compute_merge_tab_insert_index(4, Some(1.8)), 4);

        // Tab bar insert ratio
        assert!((compute_tab_bar_insert_ratio(100, 100, 1100) - 0.0).abs() < 1e-6);
        assert!((compute_tab_bar_insert_ratio(600, 100, 1100) - 0.5).abs() < 1e-6);
        assert!((compute_tab_bar_insert_ratio(1100, 100, 1100) - 1.0).abs() < 1e-6);
        assert!((compute_tab_bar_insert_ratio(50, 100, 1100) - 0.0).abs() < 1e-6);

        // Tab bar strip DPI hit-test (64px at 96 DPI, 96px at 144 DPI)
        assert!(point_in_tab_bar_strip(200, 120, 100, 100, 1100, 900, 96));
        assert!(!point_in_tab_bar_strip(200, 164, 100, 100, 1100, 900, 96));
        assert!(point_in_tab_bar_strip(200, 195, 100, 100, 1100, 900, 144));
        assert!(!point_in_tab_bar_strip(200, 196, 100, 100, 1100, 900, 144));
    }

    #[test]
    fn right_drag_destination_rejects_self_descendant_and_missing_dir() {
        let root = std::env::temp_dir().join(format!("luma-rd-{}", std::process::id()));
        let src = root.join("outer");
        let inside = src.join("inner");
        let sibling = root.join("sibling");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let sources = vec![src.clone()];
        assert!(!super::win_app::is_valid_right_drag_destination(&sources, &src));
        assert!(!super::win_app::is_valid_right_drag_destination(&sources, &inside));
        assert!(super::win_app::is_valid_right_drag_destination(&sources, &sibling));
        assert!(!super::win_app::is_valid_right_drag_destination(&sources, &root.join("missing")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
