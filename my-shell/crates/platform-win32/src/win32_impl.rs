//! Windows 11 native OS adapter implementation (`#[cfg(windows)]`).
//! - FFI `catch_unwind` guard + panic recovery hook
//! - Dual hidden windows: `ShellBroadcastWindow` (top-level hidden) & `UiMessageWindow` (`HWND_MESSAGE`)
//! - Dedicated `WinEventHookThread` (blocking `GetMessageW`, re-entrancy safe, clean `UnhookWinEvent` shutdown)
//! - `Win32WakerBackend` implementing `shell_core::WakerBackend`
//! - `WindowFilter` (Visible + `DWMWA_CLOAKED` + `WS_EX_TOOLWINDOW`/`APPWINDOW` + `GW_OWNER` + shell classes)
//! - `OriginalShellState` capture & lossless idempotent restoration (`GetMonitorInfoW` + `SPI_SETWORKAREA`)
//! - Official Win11 DWM Acrylic backdrop + rounded corners + Private Working Set telemetry

use crate::clock::ms_until_next_minute;
use crate::registry::WindowIdRegistry;
use shell_core::{EventInbox, WakeChannel, WakerBackend};
use shell_protocol::{
    CoalesceKey, MonitorId, MonitorInfo, MonitorWorkAreaSnapshot, OriginalShellState, Rect, ShellHostMode,
    SystemEvent, WindowEntry,
};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use thiserror::Error;
use windows::core::{w, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_CLOAKED,
    DWMWA_EXTENDED_FRAME_BOUNDS,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMSBT_TRANSIENTWINDOW, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, GetDpiForMonitor, GetDpiForWindow,
    GetThreadDpiAwarenessContext, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHQueryUserNotificationState, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE,
    ABM_SETPOS, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, QUNS_BUSY,
    QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GA_ROOT, GA_ROOTOWNER, GetAncestor,
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    IsZoomed, LoadCursorW, PostMessageW,
    PostThreadMessageW, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetWindowPos,
    ShowWindow, ShowWindowAsync, SystemParametersInfoW,
    TranslateMessage, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, HWND_MESSAGE, IDC_ARROW, MSG, OBJID_WINDOW,
    SPIF_SENDCHANGE, SPI_SETWORKAREA, SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_QUIT, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_CHILD, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

pub const WM_SHELL_WAKE_IMMEDIATE: u32 = WM_APP + 1;
pub const WM_SHELL_WAKE_COALESCED: u32 = WM_APP + 2;
pub const WM_SHELL_WAKE_VSYNC: u32 = WM_APP + 3;
pub const WM_SHELL_APPBAR_CALLBACK: u32 = WM_APP + 10;

#[derive(Debug, Error)]
pub enum Win32Error {
    #[error("Win32 API call failed: {0}")]
    Api(#[from] windows::core::Error),
    #[error("Manifest Per-Monitor V2 DPI awareness missing and fallback API failed")]
    DpiAwarenessFailed,
}

/// Wraps any `extern "system"` callback so a Rust panic never unwinds across the FFI boundary.
#[inline]
pub fn ffi_guard<T, F: FnOnce() -> T>(fallback: T, f: F) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(_) => {
            tracing::error!("Caught panic at extern \"system\" FFI boundary; returning fallback");
            fallback
        }
    }
}

/// Verifies Per-Monitor V2 DPI awareness declared in `app.manifest`.
pub fn verify_or_enable_dpi_awareness() -> Result<(), Win32Error> {
    unsafe {
        let current = GetThreadDpiAwarenessContext();
        if AreDpiAwarenessContextsEqual(current, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .as_bool()
        {
            return Ok(());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .map_err(|_| Win32Error::DpiAwarenessFailed)?;
        Ok(())
    }
}

/// Returns `(hour, minute, ms_until_next_minute)` from Win32 `GetLocalTime`.
pub fn current_local_clock() -> (u8, u8, u32) {
    unsafe {
        let st = GetLocalTime();
        let delay = ms_until_next_minute(st.wSecond, st.wMilliseconds);
        (st.wHour as u8, st.wMinute as u8, delay)
    }
}

/// Returns current process Private Working Set / PrivateUsage in MiB for M1/M2 telemetry.
pub fn current_private_memory_mb() -> Option<f64> {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut pmc).cast(),
            pmc.cb,
        )
        .is_ok()
        {
            return Some(pmc.PrivateUsage as f64 / (1024.0 * 1024.0));
        }
        None
    }
}

/// Returns primary monitor physical bounds (`rcMonitor`) and DPI for auto-sizing the floating bar.

/// Deterministic FNV-1a 64-bit hash of monitor device name (`\\.\DISPLAY1`) into `MonitorId`.
pub fn monitor_id_from_device_name(name: &str) -> MonitorId {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in name.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    MonitorId(hash)
}

/// Enumerates all active physical monitors with independent per-monitor DPI, bounds, and work areas.
pub fn enumerate_all_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        ffi_guard(BOOL(1), || unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
                let end = info
                    .szDevice
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(info.szDevice.len());
                let device_name = String::from_utf16_lossy(&info.szDevice[..end]);
                let mut dpi_x = 96u32;
                let mut dpi_y = 96u32;
                let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
                let is_primary = (info.monitorInfo.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY
                let mon_rc = info.monitorInfo.rcMonitor;
                let work_rc = info.monitorInfo.rcWork;
                let list = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
                list.push(MonitorInfo {
                    id: monitor_id_from_device_name(&device_name),
                    device_name,
                    is_primary,
                    dpi: dpi_x.max(96),
                    bounds: Rect {
                        left: mon_rc.left,
                        top: mon_rc.top,
                        right: mon_rc.right,
                        bottom: mon_rc.bottom,
                    },
                    work_area: Rect {
                        left: work_rc.left,
                        top: work_rc.top,
                        right: work_rc.right,
                        bottom: work_rc.bottom,
                    },
                });
            }
            BOOL(1)
        })
    }

    let mut out: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(std::ptr::from_mut(&mut out) as isize));
    }
    // Keep primary monitor first for deterministic ordering.
    out.sort_by_key(|m| (!m.is_primary, m.device_name.clone()));
    out
}

/// Returns the `MonitorId` of the monitor containing `hwnd`.
pub fn monitor_id_for_hwnd(hwnd: HWND) -> Option<MonitorId> {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
            let end = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let device_name = String::from_utf16_lossy(&info.szDevice[..end]);
            return Some(monitor_id_from_device_name(&device_name));
        }
        None
    }
}

/// Reads visible window bounds via `DWMWA_EXTENDED_FRAME_BOUNDS` (excludes invisible Win11
/// shadow/resize margins), falling back to `GetWindowRect`.
pub fn read_window_visible_bounds(hwnd: HWND) -> Rect {
    unsafe {
        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut rc).cast::<c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return Rect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
        }
        read_window_rect(hwnd)
    }
}

/// Returns true for desktop wallpaper hosts and our own shell windows so they never trigger fullscreen suspend.
/// Returns true for LumaShell's own floating UI windows.
pub fn is_luma_own_window(hwnd: HWND) -> bool {
    unsafe {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        matches!(
            name.as_str(),
            "MyShellZeroBarWindow"
                | "MyShellDockWindow"
                | "MyShellLauncherWindow"
                | "MyShellContextMenuWindow"
                | "LumaShellDropOutline"
                | "LumaShellThumbDrag"
                | "LumaShellRadialWindow"
                | "LumaShellAltTabWindow"
                | "LumaShellFlyTransition"
                | "LumaShellTrayOverflow"
                | "LumaShellClockPopup"
                | "LumaShellDockPreview"
                | "LumaShellDesktop"
                | "MyShellBroadcastWindow"
                | "MyShellUiMessageWindow"
        )
    }
}

/// Returns true for desktop wallpaper hosts, Explorer shell chrome, and our own shell windows.
pub fn is_desktop_or_shell_window(hwnd: HWND) -> bool {
    unsafe {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if matches!(
            name.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "Windows.UI.Core.CoreWindow"
                | "MyShellZeroBarWindow"
                | "MyShellDockWindow"
                | "MyShellLauncherWindow"
                | "MyShellContextMenuWindow"
                | "LumaShellDropOutline"
                | "LumaShellThumbDrag"
                | "LumaShellRadialWindow"
                | "LumaShellAltTabWindow"
                | "LumaShellFlyTransition"
                | "LumaShellTrayOverflow"
                | "LumaShellClockPopup"
                | "LumaShellDockPreview"
                | "LumaShellDesktop"
                | "MyShellBroadcastWindow"
                | "MyShellUiMessageWindow"
        ) {
            return true;
        }
        is_ignored_tray_helper_title(&read_window_title(hwnd))
    }
}

fn is_ignored_tray_helper_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty()
        || matches!(
            t,
            "Program Manager"
                | "vmware-tray Main UI Window"
                | "PToyTrayIconWindow"
                | "Ditto"
        )
        || t.ends_with("TrayIconWindow")
        || t.ends_with("Tray Icon Window")
        || t.starts_with("wetype.update.util")
        || t.starts_with("系统时钟")
        || t.starts_with("System Clock")
        || t == "Windows Shell Experience Host"
        || t == "任务视图" 
}

/// Gracefully requests a window to close via `WM_CLOSE`.
pub fn close_window_graceful(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, WM_CLOSE};
    unsafe {
        if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Shows or hides a shell bar window without stealing focus from the active application.

/// Creates the M3 floating bottom Dock window (`MyShellDockWindow`) with Win11 DComp support.
pub fn create_floating_dock_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("MyShellDockWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("MyShell Dock"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

/// Repositions and resizes a shell window without activating or altering Z-order.
pub fn reposition_shell_window(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width.max(1),
            height.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Moves & raises a shell overlay window strictly to `HWND_TOPMOST` (so DragIconOverlay stays above Dock & Thumbnail).
pub fn reposition_shell_window_topmost(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW};
    unsafe {
        if !hwnd.0.is_null() {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

/// Returns true if `hwnd` is a `WS_EX_LAYERED` window with `LWA_ALPHA` and `alpha <= 8`
/// (e.g., hidden/transparent clipboard utilities like Ditto that stay `WS_VISIBLE` at 0 opacity).
pub fn is_transparent_zero_alpha_window(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED,
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_LAYERED.0) == 0 {
            return false;
        }
        let mut alpha: u8 = 255;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && (flags.0 & LWA_ALPHA.0) != 0
            && alpha <= 8
        {
            return true;
        }
        false
    }
}

/// Returns true if `hwnd` is maximized (used for Dock smart auto-dodge).

/// Returns true if `hwnd` is currently minimized (`IsIconic`).
pub fn is_window_minimized(hwnd: HWND) -> bool {
    unsafe { !hwnd.0.is_null() && IsIconic(hwnd).as_bool() }
}

/// Returns the restored screen `Rect` for a minimized window using `GetWindowPlacement`
/// (converting workspace coordinates to virtual screen coordinates when needed).
pub fn read_window_restore_bounds(hwnd: HWND) -> Rect {
    use windows::Win32::Graphics::Gdi::MONITORINFO;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
    unsafe {
        if hwnd.0.is_null() {
            return Rect::default();
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            let r = wp.rcNormalPosition;
            if r.right > r.left && r.bottom > r.top {
                // rcNormalPosition is in workspace coords relative to monitor work_area origin
                let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(mon, &mut mi).as_bool() {
                    let dx = mi.rcWork.left - mi.rcMonitor.left;
                    let dy = mi.rcWork.top - mi.rcMonitor.top;
                    return Rect {
                        left: r.left + dx,
                        top: r.top + dy,
                        right: r.right + dx,
                        bottom: r.bottom + dy,
                    };
                }
                return Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                };
            }
        }
        read_window_visible_bounds(hwnd)
    }
}

pub fn is_window_maximized(hwnd: HWND) -> bool {
    unsafe { !hwnd.0.is_null() && IsZoomed(hwnd).as_bool() }
}

/// Focuses an inactive/minimized window, or minimizes it if already active.
/// Gracefully ignores UIPI access denials on elevated windows.

pub fn capture_mouse(hwnd: HWND) {
    unsafe {
        let _ = SetCapture(hwnd);
    }
}

pub fn release_mouse_capture() {
    unsafe {
        let _ = ReleaseCapture();
    }
}

pub fn cursor_screen_pos() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            (pt.x, pt.y)
        } else {
            (0, 0)
        }
    }
}

/// Teleports `hwnd` onto `target_work_area` (e.g., pulling a window from Monitor 2 to Monitor 1
/// or throwing from Monitor 1 to Monitor 2), preserving maximized state cleanly and focusing it.
pub fn teleport_window_to_monitor(hwnd: HWND, target_work_area: Rect, target_bounds: (i32, i32, i32, i32)) {
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        let was_maximized = IsZoomed(hwnd).as_bool();
        let was_minimized = IsIconic(hwnd).as_bool();
        if was_maximized || was_minimized {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let (x, y, w, h) = target_bounds;
        let _ = SetWindowPos(
            hwnd,
            None,
            x.max(target_work_area.left),
            y.max(target_work_area.top),
            w.max(320),
            h.max(240),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        if was_maximized {
            let _ = ShowWindowAsync(hwnd, SW_MAXIMIZE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn focus_or_toggle_window(hwnd: HWND, is_currently_active: bool) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId,
        ASFW_ANY,
    };
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        if is_currently_active && !IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        // Grant foreground lock permission cleanly (fixes Alt+Tab / Alt+` activation under Win11 lock)
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0xE8),
                        wScan: 0,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0x5348_454C,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0xE8),
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0x5348_454C,
                    },
                },
            },
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        let _ = AllowSetForegroundWindow(ASFW_ANY);

        let cur_tid = GetCurrentThreadId();
        let fg_hwnd = GetForegroundWindow();
        let fg_tid = if !fg_hwnd.0.is_null() {
            GetWindowThreadProcessId(fg_hwnd, None)
        } else {
            0
        };
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

/// Requests `WM_MOUSELEAVE` notification for hover highlight cleanup on the Dock.

/// Creates the M3 `Alt+Space` floating Launcher window (activatable for keyboard input, starts hidden).
pub fn create_floating_launcher_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("MyShellLauncherWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("MyShell Launcher"),
            WS_POPUP, // starts hidden until Alt+Space
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}


/// Creates the floating acrylic right-click Context Menu window with its own dedicated
/// Win32 window class (`MyShellContextMenuWindow`) so it never collides with `MyShellLauncherWindow`.
pub fn create_floating_context_menu_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("MyShellContextMenuWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell ContextMenu"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}





/// Creates the Stage F r3 Windows 11-style Dock Hover Thumbnail Preview Strip window
/// (`LumaShellDockPreview`, non-activating so hovering never steals focus).
pub fn create_floating_dock_preview_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellDockPreview");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell DockPreview"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

pub fn create_floating_monitor_picker_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellMonitorPicker");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell DockPreview"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

pub fn create_floating_drag_icon_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellDragIcon");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell DockPreview"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

/// Creates the Stage F floating Clock & Quick Calendar Popover window with its own
/// dedicated Win32 window class (`LumaShellClockPopup`).
pub fn create_floating_clock_popup_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellClockPopup");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell ClockPopup"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        // Multiple Topbar popups (ControlCenter, Volume, Monitor, Privacy, QuickList, Clock)
        // share this window class; explicitly bind each HWND to its own wnd_proc so messages
        // are never misrouted to the first-registered popup's window procedure.
        use windows::Win32::UI::WindowsAndMessaging::{GWLP_WNDPROC, SetWindowLongPtrW};
        let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wnd_proc as usize as isize);
        Ok(hwnd)
    }
}

/// Returns the current local `(year, month, day)` via Win32 `GetLocalTime`.
pub fn current_local_date() -> (i32, u32, u32) {
    unsafe {
        let st = GetLocalTime();
        (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
    }
}

/// Creates the Stage E floating Tray Overflow Drawer window with its own dedicated
/// Win32 window class (`LumaShellTrayOverflow`).
pub fn create_floating_tray_overflow_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellTrayOverflow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell TrayOverflow"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

/// Creates the Stage B floating rotatable Radial Taskbar window with its own dedicated
/// Win32 window class (`LumaShellRadialWindow`). Non-activating so holding `Win` stays seamless.
pub fn create_floating_radial_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellRadialWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell Radial"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}


/// Creates the Stage C dual-view `Alt+Tab` switcher window (`LumaShellAltTabWindow`).
pub fn create_floating_alttab_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellAltTabWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("LumaShell AltTab"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

/// Registers test-only hotkeys (`Ctrl+Alt+R`, `Ctrl+Alt+Right`, `Ctrl+Alt+Left`, `Ctrl+Alt+Return`)
/// ONLY when `LUMA_TEST_RADIAL=1` is set so automated hardware tests can drive the Radial Taskbar.
pub fn register_test_radial_hotkeys(hwnd: HWND, base_id: i32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::MOD_CONTROL;
    let mods = MOD_CONTROL | MOD_ALT;
    unsafe {
        let a = RegisterHotKey(Some(hwnd), base_id, mods, b'R' as u32).is_ok();
        let _ = RegisterHotKey(Some(hwnd), base_id + 1, mods, 0x27); // VK_RIGHT
        let _ = RegisterHotKey(Some(hwnd), base_id + 2, mods, 0x25); // VK_LEFT
        let _ = RegisterHotKey(Some(hwnd), base_id + 3, mods, 0x0D); // VK_RETURN
        a
    }
}

pub fn register_alt_space_hotkey(hwnd: HWND, id: i32) -> bool {
    const VK_SPACE: u32 = 0x20;
    unsafe { RegisterHotKey(Some(hwnd), id, MOD_ALT | MOD_NOREPEAT, VK_SPACE).is_ok() }
}

pub fn unregister_hotkey(hwnd: HWND, id: i32) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
    }
}

pub fn show_and_focus_launcher(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn request_mouse_leave_tracking(hwnd: HWND) {
    unsafe {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = TrackMouseEvent(&mut tme);
    }
}

pub fn set_bar_window_visible(hwnd: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

pub fn primary_monitor_bounds() -> Rect {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
            let rc = info.monitorInfo.rcMonitor;
            return Rect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
        }
        Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    }
}

pub fn window_dpi(hwnd: HWND) -> f32 {
    unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96.0 } else { d as f32 }
    }
}

/// Reads window title safely without blocking (empty string if inaccessible/empty).
pub fn read_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

pub fn read_window_pid_tid(hwnd: HWND) -> (u32, u32) {
    unsafe {
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid, tid)
    }
}

pub fn read_window_rect(hwnd: HWND) -> Rect {
    unsafe {
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_ok() {
            Rect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            }
        } else {
            Rect::default()
        }
    }
}

pub fn current_foreground_title() -> Option<(HWND, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        Some((hwnd, read_window_title(hwnd)))
    }
}

/// Win32 `WakerBackend` posting to the dedicated `HWND_MESSAGE` (`UiMessageWindow`).
pub struct Win32WakerBackend {
    msg_hwnd: AtomicIsize,
}

impl Win32WakerBackend {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            msg_hwnd: AtomicIsize::new(hwnd.0 as isize),
        }
    }

    pub fn clear_hwnd(&self) {
        self.msg_hwnd.store(0, Ordering::Release);
    }
}

impl WakerBackend for Win32WakerBackend {
    fn post_wake(&self, channel: WakeChannel) {
        let raw = self.msg_hwnd.load(Ordering::Acquire);
        if raw == 0 {
            return;
        }
        let msg = match channel {
            WakeChannel::Immediate => WM_SHELL_WAKE_IMMEDIATE,
            WakeChannel::Coalesced => WM_SHELL_WAKE_COALESCED,
            WakeChannel::Vsync => WM_SHELL_WAKE_VSYNC,
        };
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut c_void)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Dual hidden windows created on the main UI thread:
/// - `broadcast_hwnd`: hidden top-level window receiving `TaskbarCreated` & system broadcasts
/// - `message_hwnd`: `HWND_MESSAGE` window receiving internal `UiWaker` wakeups
pub struct HiddenMessageWindows {
    pub broadcast_hwnd: HWND,
    pub message_hwnd: HWND,
    pub msg_taskbar_created: u32,
}

impl HiddenMessageWindows {
    pub fn create(
        broadcast_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
        message_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    ) -> Result<Self, Win32Error> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let msg_taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));

            let bc_class = w!("MyShellBroadcastWindow");
            let wc_bc = WNDCLASSW {
                lpfnWndProc: Some(broadcast_proc),
                hInstance: hinst.into(),
                lpszClassName: bc_class,
                ..Default::default()
            };
            RegisterClassW(&wc_bc);

            let msg_class = w!("MyShellUiMessageWindow");
            let wc_msg = WNDCLASSW {
                lpfnWndProc: Some(message_proc),
                hInstance: hinst.into(),
                lpszClassName: msg_class,
                ..Default::default()
            };
            RegisterClassW(&wc_msg);

            let broadcast_hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                bc_class,
                w!("MyShellBroadcast"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                None,
            )?;

            let message_hwnd = CreateWindowExW(
                Default::default(),
                msg_class,
                w!("MyShellUiMessage"),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinst.into()),
                None,
            )?;

            Ok(Self {
                broadcast_hwnd,
                message_hwnd,
                msg_taskbar_created,
            })
        }
    }
}

impl Drop for HiddenMessageWindows {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.message_hwnd);
            let _ = DestroyWindow(self.broadcast_hwnd);
        }
    }
}

/// Complete taskbar & Alt+Tab eligibility filter (v1.2 Section 5.2 + r121 3-layer filter).
pub fn is_taskbar_eligible_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        // Layer 1 (r121): Reject all WS_CHILD and non-root windows immediately!
        // WinEvent hooks fire for WS_CHILD windows (e.g. WinUI3 ReunionCaptionControlsWindow,
        // Non Client Input Sink Window, RDP/Sandbox Output Painter Window & DX Child) whose
        // GW_OWNER is NULL. Normal frameless Qt/Electron/WPF windows are always top-level roots.
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if (style & WS_CHILD.0) != 0 {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        if !root.0.is_null() && root != hwnd {
            return false;
        }

        // Layer 2: Fast local Win32 styles, click-through overlay & full owner chain BEFORE DWM LPC
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_appwindow = (ex_style & WS_EX_APPWINDOW.0) != 0;
        let has_toolwindow = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
        let has_noactivate = (ex_style & 0x0800_0000) != 0; // WS_EX_NOACTIVATE
        let has_transparent = (ex_style & WS_EX_TRANSPARENT.0) != 0;
        if (has_toolwindow || has_noactivate || has_transparent) && !has_appwindow {
            return false;
        }
        if is_transparent_zero_alpha_window(hwnd) {
            return false;
        }
        // Full owner chain check (GA_ROOTOWNER catches multi-level owned helper/popup chains
        // as well as direct GW_OWNER; single check replaces previous duplicate GW_OWNER calls).
        if !has_appwindow {
            let root_owner = GetAncestor(hwnd, GA_ROOTOWNER);
            if !root_owner.0.is_null() && root_owner != hwnd {
                return false;
            }
            if let Ok(owner) = GetWindow(hwnd, GW_OWNER)
                && !owner.0.is_null()
            {
                return false;
            }
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return false;
        }
        // NOTE (r54): Do NOT filter out WS_DISABLED (0x0800_0000)! Windows sets WS_DISABLED on
        // a visible parent app window (e.g. Luma Files, Process Explorer) whenever it opens a
        // modal dialog (Properties / Save As / popup); filtering it caused the app to vanish from Dock.
        if !IsIconic(hwnd).as_bool() {
            let r = read_window_rect(hwnd);
            if (r.right - r.left) <= 2 || (r.bottom - r.top) <= 2 {
                return false;
            }
            if r.right <= -20000 || r.bottom <= -20000 {
                return false;
            }
        }

        // Layer 3: Narrow system-shell bridge class fallback (no ad-hoc child class blocklist needed)
        let mut class_buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if matches!(
                class_name.as_str(),
                "TrayClockWClass"
                    | "ClockTooltipWindow"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelOverflowWindow"
                    | "Xaml_WindowedPopupClass"
                    | "PopupHost"
                    | "tooltips_class32"
                    | "Windows.UI.Core.CoreWindow"
            ) {
                return false;
            }
            if matches!(
                class_name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "MyShellZeroBarWindow" | "MyShellDockWindow" | "MyShellLauncherWindow" | "MyShellContextMenuWindow" | "LumaShellDropOutline" | "LumaShellThumbDrag" | "LumaShellRadialWindow" | "LumaShellAltTabWindow" | "LumaShellFlyTransition" | "LumaShellTrayOverflow" | "LumaShellClockPopup" | "LumaShellDockPreview"
                | "LumaShellDesktop"
            ) {
                return false;
            }
        }
        if is_ignored_tray_helper_title(&read_window_title(hwnd)) {
            return false;
        }
        true
    }
}

/// Enumerates current taskbar-eligible top-level windows for startup snapshot sync
/// (called AFTER `WinEventHookThread::start` to prevent startup race gaps).
pub fn enumerate_initial_windows(registry: &WindowIdRegistry) -> Vec<WindowEntry> {
    struct Ctx<'a> {
        registry: &'a WindowIdRegistry,
        out: Vec<WindowEntry>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        ffi_guard(BOOL(1), || unsafe {
            if !is_taskbar_eligible_window(hwnd) {
                return BOOL(1);
            }
            let ctx = &mut *(lparam.0 as *mut Ctx<'_>);
            let (pid, tid) = read_window_pid_tid(hwnd);
            let id = ctx.registry.register_or_get(hwnd.0 as isize, pid, tid);
            let title = read_window_title(hwnd);
            let rect = read_window_rect(hwnd);
            ctx.out.push(WindowEntry {
                id,
                pid,
                tid,
                monitor: monitor_id_for_hwnd(hwnd).unwrap_or(MonitorId(1)),
                title: Arc::from(title),
                app_id: Arc::from(""),
                rect,
                icon: None,
                visible: true,
                cloaked: false,
                minimized: is_window_minimized(hwnd),
                flashing: false,
            });
            BOOL(1)
        })
    }

    let mut ctx = Ctx {
        registry,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(std::ptr::from_mut(&mut ctx) as isize));
    }
    ctx.out
}

/// Dedicated WinEvent hook listener thread running a blocking `GetMessageW` loop.
/// Re-entrancy safe: callbacks only extract params and push to `EventInbox`.
struct HookContext {
    inbox: Arc<EventInbox<Win32WakerBackend>>,
    registry: Arc<WindowIdRegistry>,
}

static HOOK_CTX: OnceLock<HookContext> = OnceLock::new();
static TASKBAR_SUPPRESSION_ACTIVE: AtomicBool = AtomicBool::new(false);
static SUPPRESSED_PRIMARY_TRAY: AtomicIsize = AtomicIsize::new(0);
static SUPPRESSED_NATIVE_TOAST_HWND: AtomicIsize = AtomicIsize::new(0);

/// Enables or disables instant zero-polling taskbar + native toast suppression inside `WinEventHookThread`.
pub fn set_taskbar_suppression_active(active: bool) {
    TASKBAR_SUPPRESSION_ACTIVE.store(active, Ordering::Release);
    if !active {
        SUPPRESSED_PRIMARY_TRAY.store(0, Ordering::Release);
        let prev_toast = SUPPRESSED_NATIVE_TOAST_HWND.swap(0, Ordering::AcqRel);
        if prev_toast != 0 {
            unsafe {
                let hwnd = HWND(prev_toast as *mut c_void);
                let uncloak: u32 = 0;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAK,
                    std::ptr::from_ref(&uncloak).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }
}

fn read_hwnd_process_exe_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_h,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(proc_h);
        if !ok || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/']).next().unwrap_or("").to_string()
    }
}

#[inline]
fn is_native_toast_hwnd(hwnd: HWND) -> bool {
    unsafe {
        let mut cbuf = [0u16; 48];
        let clen = GetClassNameW(hwnd, &mut cbuf);
        if clen <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&cbuf[..clen as usize]);
        if cls != "Windows.UI.Core.CoreWindow" {
            return false;
        }
        let exe = read_hwnd_process_exe_name(hwnd);
        if !exe.eq_ignore_ascii_case("shellexperiencehost.exe") {
            return false;
        }
        let title = read_window_title(hwnd);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let is_topmost_noactivate =
            (ex & WS_EX_TOPMOST.0) != 0 && (ex & WS_EX_NOACTIVATE.0) != 0;
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        let dpi = window_dpi(hwnd).max(96.0);
        let scale = 96.0 / dpi;
        let w_dip = ((rc.right - rc.left).max(0) as f32) * scale;
        let h_dip = ((rc.bottom - rc.top).max(0) as f32) * scale;
        crate::is_native_toast_window_match(
            &cls,
            &exe,
            &title,
            is_topmost_noactivate,
            w_dip,
            h_dip,
        )
    }
}

#[inline]
fn suppress_native_toast_hwnd_async(hwnd: HWND) {
    unsafe {
        let cloak: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            std::ptr::from_ref(&cloak).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
        let _ = SetWindowPos(
            hwnd,
            None,
            -32000,
            -32000,
            0,
            0,
            SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_HIDEWINDOW
                | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// Immediately enumerates top-level windows and suppresses any visible Windows native notification toast popup
/// hosted by `ShellExperienceHost.exe` without disabling WpnUserService / wpndatabase delivery.
pub fn suppress_native_toast_windows() {
    unsafe extern "system" fn enum_cb(hwnd: HWND, _lparam: LPARAM) -> BOOL {
        ffi_guard(BOOL(1), || {
            if is_native_toast_hwnd(hwnd) {
                SUPPRESSED_NATIVE_TOAST_HWND.store(hwnd.0 as isize, Ordering::Release);
                suppress_native_toast_hwnd_async(hwnd);
            }
            BOOL(1)
        })
    }
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(0));
    }
}

pub fn is_taskbar_suppression_active() -> bool {
    TASKBAR_SUPPRESSION_ACTIVE.load(Ordering::Acquire)
}

#[inline]
fn suppress_taskbar_hwnd_async(hwnd: HWND) {
    unsafe {
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_HIDEWINDOW
                | SWP_ASYNCWINDOWPOS,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskbarClass {
    None,
    Primary,
    Secondary,
}

#[inline]
fn classify_taskbar_hwnd(hwnd: HWND) -> TaskbarClass {
    unsafe {
        let mut buf = [0u16; 48];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return TaskbarClass::None;
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == "Shell_TrayWnd" {
            TaskbarClass::Primary
        } else if name == "Shell_SecondaryTrayWnd" {
            TaskbarClass::Secondary
        } else {
            TaskbarClass::None
        }
    }
}

pub struct WinEventHookThread {
    thread_id: Arc<AtomicU32>,
    join_handle: Option<JoinHandle<()>>,
}

impl WinEventHookThread {
    pub fn start(
        inbox: Arc<EventInbox<Win32WakerBackend>>,
        registry: Arc<WindowIdRegistry>,
    ) -> Self {
        let _ = HOOK_CTX.set(HookContext { inbox, registry });
        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_clone = Arc::clone(&thread_id);

        let handle = thread::Builder::new()
            .name("win-event-hook".to_string())
            .spawn(move || unsafe {
                tid_clone.store(GetCurrentThreadId(), Ordering::Release);

                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                let h_fg = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h_obj = SetWinEventHook(
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_NAMECHANGE,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h_cloak = SetWinEventHook(
                    EVENT_OBJECT_CLOAKED,
                    EVENT_OBJECT_UNCLOAKED,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h_min = SetWinEventHook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZEEND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                for hook in [h_fg, h_obj, h_cloak, h_min] {
                    if !hook.is_invalid() {
                        let _ = UnhookWinEvent(hook);
                    }
                }
            })
            .expect("spawn win-event-hook thread");

        Self {
            thread_id,
            join_handle: Some(handle),
        }
    }

    pub fn stop(mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(h) = self.join_handle.take() {
            let _ = h.join();
        }
    }
}

fn try_register_eligible_window(ctx: &HookContext, hwnd: HWND) -> Option<shell_protocol::WindowId> {
    if is_luma_own_window(hwnd)
        || is_desktop_or_shell_window(hwnd)
        || !is_taskbar_eligible_window(hwnd)
    {
        return None;
    }
    let title = read_window_title(hwnd);
    if title.trim().is_empty() || is_ignored_tray_helper_title(&title) {
        return None;
    }
    let raw_hwnd = hwnd.0 as isize;
    let (pid, tid) = read_window_pid_tid(hwnd);
    let id = ctx.registry.register_or_get(raw_hwnd, pid, tid);
    ctx.inbox.push_critical(SystemEvent::WindowCreated {
        id,
        pid,
        tid,
        monitor: monitor_id_for_hwnd(hwnd).unwrap_or(MonitorId(1)),
        title: Arc::from(title),
        app_id: Arc::from(""),
        rect: read_window_visible_bounds(hwnd),
        visible: true,
        cloaked: false,
    });
    Some(id)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    ffi_guard((), || {
        if hwnd.0.is_null() || id_object != OBJID_WINDOW.0 || id_child != 0 {
            return;
        }
        let Some(ctx) = HOOK_CTX.get() else {
            return;
        };
        let raw_hwnd = hwnd.0 as isize;
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                if is_luma_own_window(hwnd) {
                    return;
                }
                if is_desktop_or_shell_window(hwnd) || is_transparent_zero_alpha_window(hwnd) {
                    ctx.inbox.push_critical(SystemEvent::FocusChanged(None));
                    return;
                }
                // Respect WS_EX_APPWINDOW on owned windows (Qt/Electron/WPF/WeChat/QQ/Steam) via is_taskbar_eligible_window!
                if let Some(id) = try_register_eligible_window(ctx, hwnd) {
                    ctx.inbox.push_critical(SystemEvent::FocusChanged(Some(id)));
                }
            }
            EVENT_OBJECT_NAMECHANGE => {
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    let title = read_window_title(hwnd);
                    ctx.inbox.push_coalesced(
                        CoalesceKey::WindowTitle(id),
                        SystemEvent::WindowTitleChanged {
                            id,
                            title: Arc::from(title),
                        },
                    );
                } else {
                    // Catch apps (Electron/Chromium/WinUI/Qt) that set their window title AFTER initial show!
                    let _ = try_register_eligible_window(ctx, hwnd);
                }
            }
            EVENT_SYSTEM_MINIMIZESTART => {
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowMinimized {
                        id,
                        minimized: true,
                    });
                }
            }
            EVENT_SYSTEM_MINIMIZEEND => {
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowMinimized {
                        id,
                        minimized: false,
                    });
                }
            }
            EVENT_OBJECT_DESTROY => {
                if let Some(id) = ctx.registry.remove(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowDestroyed(id));
                }
            }
            EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW => {
                // Zero-polling instant taskbar suppression when explorer.exe restarts.
                if TASKBAR_SUPPRESSION_ACTIVE.load(Ordering::Acquire) {
                    let cached_primary = SUPPRESSED_PRIMARY_TRAY.load(Ordering::Acquire);
                    let cls = if raw_hwnd == cached_primary && cached_primary != 0 {
                        TaskbarClass::Primary
                    } else {
                        classify_taskbar_hwnd(hwnd)
                    };
                    if cls != TaskbarClass::None {
                        if cls == TaskbarClass::Primary {
                            SUPPRESSED_PRIMARY_TRAY.store(raw_hwnd, Ordering::Release);
                        }
                        suppress_taskbar_hwnd_async(hwnd);
                        if event == EVENT_OBJECT_SHOW || raw_hwnd != cached_primary {
                            ctx.inbox.push_critical(SystemEvent::TaskbarRecreated);
                        }
                        return;
                    }
                    let cached_toast = SUPPRESSED_NATIVE_TOAST_HWND.load(Ordering::Acquire);
                    if (raw_hwnd == cached_toast && cached_toast != 0) || is_native_toast_hwnd(hwnd) {
                        SUPPRESSED_NATIVE_TOAST_HWND.store(raw_hwnd, Ordering::Release);
                        suppress_native_toast_hwnd_async(hwnd);
                        return;
                    }
                }
                if event == EVENT_OBJECT_SHOW {
                    if let Some(id) = ctx.registry.get(raw_hwnd) {
                        ctx.inbox.push_critical(SystemEvent::WindowShown(id));
                    } else {
                        // Register newly shown top-level windows even if they didn't take foreground yet!
                        let _ = try_register_eligible_window(ctx, hwnd);
                    }
                }
            }
            EVENT_OBJECT_LOCATIONCHANGE => {
                // O(1) integer check so normal window drags incur zero GetClassNameW overhead.
                if TASKBAR_SUPPRESSION_ACTIVE.load(Ordering::Acquire) {
                    if raw_hwnd == SUPPRESSED_PRIMARY_TRAY.load(Ordering::Acquire) {
                        suppress_taskbar_hwnd_async(hwnd);
                        return;
                    }
                    let cached_toast = SUPPRESSED_NATIVE_TOAST_HWND.load(Ordering::Acquire);
                    if cached_toast != 0 && raw_hwnd == cached_toast {
                        suppress_native_toast_hwnd_async(hwnd);
                        return;
                    }
                }
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    let rect = read_window_visible_bounds(hwnd);
                    let monitor = monitor_id_for_hwnd(hwnd).unwrap_or(MonitorId(1));
                    ctx.inbox.push_coalesced(
                        CoalesceKey::WindowRect(id),
                        SystemEvent::WindowRectChanged { id, monitor, rect },
                    );
                } else {
                    // Catch apps (Electron/Chromium/WinUI3/Qt) that start 0x0 or offscreen and resize into view!
                    let _ = try_register_eligible_window(ctx, hwnd);
                }
            }
            EVENT_OBJECT_HIDE => {
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowHidden(id));
                }
            }
            EVENT_OBJECT_CLOAKED => {
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowCloakChanged {
                        id,
                        cloaked: true,
                    });
                }
            }
            EVENT_OBJECT_UNCLOAKED => {
                if TASKBAR_SUPPRESSION_ACTIVE.load(Ordering::Acquire) {
                    let cached_toast = SUPPRESSED_NATIVE_TOAST_HWND.load(Ordering::Acquire);
                    if (cached_toast != 0 && raw_hwnd == cached_toast) || is_native_toast_hwnd(hwnd) {
                        SUPPRESSED_NATIVE_TOAST_HWND.store(raw_hwnd, Ordering::Release);
                        suppress_native_toast_hwnd_async(hwnd);
                        return;
                    }
                }
                if let Some(id) = ctx.registry.get(raw_hwnd) {
                    ctx.inbox.push_critical(SystemEvent::WindowCloakChanged {
                        id,
                        cloaked: false,
                    });
                } else {
                    // Register UWP / WinUI 3 / Settings / Store windows that start cloaked and uncloak later!
                    let _ = try_register_eligible_window(ctx, hwnd);
                }
            }
            _ => {}
        }
    });
}

/// Applies Win11 official DWM Acrylic backdrop + dark mode + rounded corners.
pub fn apply_win11_acrylic_backdrop(hwnd: HWND, dark_mode: bool) -> Result<(), Win32Error> {
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        DwmExtendFrameIntoClientArea(hwnd, &margins)?;

        let dark: BOOL = dark_mode.into();
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast::<c_void>(),
            std::mem::size_of::<BOOL>() as u32,
        );

        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast::<c_void>(),
            std::mem::size_of_val(&corner) as u32,
        );

        let backdrop = DWMSBT_TRANSIENTWINDOW;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::from_ref(&backdrop).cast::<c_void>(),
            std::mem::size_of_val(&backdrop) as u32,
        )?;
        Ok(())
    }
}

/// Explicitly clears DWM system backdrop (`DWMSBT_NONE`) so `WS_EX_NOREDIRECTIONBITMAP`
/// DirectComposition windows remain 100% alpha-transparent with zero 1-frame DWM backdrop flash.
/// Enables or disables Windows DWM native show/hide/minimize transition animations
/// (`DWMWA_TRANSITIONS_FORCEDISABLED`) so they never fight with LumaShell's 180Hz animations.
pub fn set_dwm_transitions_disabled(hwnd: HWND, disabled: bool) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    let val: i32 = if disabled { 1 } else { 0 };
    unsafe {
        if !hwnd.0.is_null() {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &val as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}


/// Clips a floating popup HWND (including both Direct2D and child DWM thumbnails) to
/// `(left, top, right, bottom)` in window-local physical pixels with rounded corners.
pub fn set_window_round_clip(hwnd: HWND, left: i32, top: i32, right: i32, bottom: i32, radius: i32) {
    use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        let rgn = CreateRoundRectRgn(left, top, right.max(left + 2), bottom.max(top + 2), radius * 2, radius * 2);
        if !rgn.is_invalid() {
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
        }
    }
}

/// Clears any clip region previously set by `set_window_round_clip`.
pub fn clear_window_clip(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::SetWindowRgn;
    unsafe {
        if !hwnd.0.is_null() {
            let _ = SetWindowRgn(hwnd, None, true);
        }
    }
}

/// Temporarily dims `hwnd` to `alpha` (0..=255) for Windows Aero Peek if it is not already
/// a layered window, returning `Some(original_ex_style)` for 100% lossless restoration.
pub fn peek_dim_window(hwnd: HWND, alpha: u8) -> Option<isize> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, IsWindowVisible, SetLayeredWindowAttributes, SetWindowLongPtrW,
        LWA_ALPHA, WS_EX_LAYERED,
    };
    unsafe {
        if hwnd.0.is_null()
            || !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || is_desktop_or_shell_window(hwnd)
        {
            return None;
        }
        let orig_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // Skip windows that already manage their own WS_EX_LAYERED alpha
        if (orig_ex as u32 & WS_EX_LAYERED.0) != 0 {
            return None;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, orig_ex | (WS_EX_LAYERED.0 as isize));
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        Some(orig_ex)
    }
}

/// Restores a window previously dimmed by `peek_dim_window` back to its exact original style.
pub fn peek_restore_window(hwnd: HWND, orig_ex_style: isize) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, LWA_ALPHA,
    };
    unsafe {
        if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, orig_ex_style);
        }
    }
}

/// Enables temporary `WS_EX_LAYERED` alpha on a real window (visible or minimized) for
/// system-drawn directional minimize/restore transitions (zero thumbnails). Returns original
/// `GWL_EXSTYLE` on success, or `None` if already layered or blocked by UIPI.
pub fn begin_real_window_alpha(hwnd: HWND, alpha: u8) -> Option<isize> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, LWA_ALPHA, WS_EX_LAYERED,
    };
    unsafe {
        if hwnd.0.is_null() || !IsWindow(Some(hwnd)).as_bool() || is_desktop_or_shell_window(hwnd) {
            return None;
        }
        let orig_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if (orig_ex as u32 & WS_EX_LAYERED.0) != 0 {
            return None;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, orig_ex | (WS_EX_LAYERED.0 as isize));
        if SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA).is_err() {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, orig_ex);
            return None;
        }
        Some(orig_ex)
    }
}

/// Updates opacity on a real window currently owned by a `RealWindowTransition`.
pub fn update_real_window_alpha(hwnd: HWND, alpha: u8) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetLayeredWindowAttributes, LWA_ALPHA};
    unsafe {
        if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
}

/// Translates a real window without resizing (`SWP_NOSIZE`) so the app never reflows its UI.
pub fn move_window_pos_only(hwnd: HWND, x: i32, y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    unsafe {
        if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Returns true if `hwnd` is currently maximized or will restore to maximized.
pub fn is_window_maximized_or_restore_max(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, IsZoomed, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
    };
    unsafe {
        if hwnd.0.is_null() {
            return false;
        }
        if IsZoomed(hwnd).as_bool() {
            return true;
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            return (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0;
        }
        false
    }
}

/// Reads raw `GetWindowRect` (including invisible DWM resize borders) — exact coordinates
/// needed by `SetWindowPos` so moving a window never shrinks its size by DWM border margins.
pub fn read_window_raw_rect(hwnd: HWND) -> Rect {
    unsafe {
        if hwnd.0.is_null() {
            return Rect::default();
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            }
        } else {
            Rect::default()
        }
    }
}

/// Reads the exact raw `WINDOWPLACEMENT.rcNormalPosition` (in workspace coords) so it can be
/// preserved pixel-for-pixel across a directional minimize glide without any DWM border drift.
pub fn read_window_raw_normal_position(hwnd: HWND) -> Option<Rect> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
    unsafe {
        if hwnd.0.is_null() {
            return None;
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            let r = wp.rcNormalPosition;
            if r.right > r.left && r.bottom > r.top {
                return Some(Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                });
            }
        }
        None
    }
}

/// Atomically & synchronously minimizes `hwnd` while preserving its exact original
/// `WINDOWPLACEMENT.rcNormalPosition` (so `IsIconic(hwnd)` becomes `true` immediately and
/// restoring later lands at the exact original position & size with zero border shrinkage).
pub fn minimize_window_preserving_normal_rect(hwnd: HWND, orig_normal_pos: Rect) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, SetWindowPlacement, ShowWindow, SW_MINIMIZE, SW_SHOWMINIMIZED,
        WINDOWPLACEMENT,
    };
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let mut minimized_ok = false;
        if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            wp.rcNormalPosition = RECT {
                left: orig_normal_pos.left,
                top: orig_normal_pos.top,
                right: orig_normal_pos.right,
                bottom: orig_normal_pos.bottom,
            };
            wp.showCmd = SW_SHOWMINIMIZED.0 as u32;
            if SetWindowPlacement(hwnd, &wp).is_ok() && IsIconic(hwnd).as_bool() {
                minimized_ok = true;
            }
        }
        if !minimized_ok {
            let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            if !IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
        }
    }
}

/// Synchronously restores & focuses a minimized window so its real HWND is immediately visible
/// for 180Hz directional glide-in from the Dock icon.
pub fn restore_window_sync_and_focus(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE};
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn disable_dwm_backdrop(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
    let none_backdrop: u32 = 1; // DWMSBT_NONE
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &none_backdrop as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
    set_dwm_transitions_disabled(hwnd, true);
}

/// Enables or disables Win11 DWM Acrylic blur on a Dock/Bar window according to MotionLevel (`Off` = no blur, `Reduced/Full` = blur).
pub fn set_window_blur_enabled(hwnd: HWND, enabled: bool, dark_mode: bool, rounded: bool) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    };
    if enabled {
        let _ = apply_win11_acrylic_backdrop(hwnd, dark_mode);
    } else {
        disable_dwm_backdrop(hwnd);
    }
    let corner = if rounded { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast::<c_void>(),
            std::mem::size_of_val(&corner) as u32,
        );
    }
}

/// Clips a bottom 3-island status bar window strictly to its Left Start pill + Right Status pill,
/// leaving the center gap over the Dock 100% transparent, blur-free, and click-through.
pub fn set_window_two_pill_region(
    hwnd: HWND,
    left: (i32, i32, i32, i32),
    right: (i32, i32, i32, i32),
    radius_px: i32,
) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
    let dia = (radius_px * 2).max(2);
    unsafe {
        let r1 = CreateRoundRectRgn(left.0, left.1, left.2 + 1, left.3 + 1, dia, dia);
        let r2 = CreateRoundRectRgn(right.0, right.1, right.2 + 1, right.3 + 1, dia, dia);
        let combined = CreateRoundRectRgn(0, 0, 1, 1, 1, 1);
        let _ = CombineRgn(Some(combined), Some(r1), Some(r2), RGN_OR);
        let _ = DeleteObject(r1.into());
        let _ = DeleteObject(r2.into());
        // SetWindowRgn takes ownership of `combined` on success.
        if SetWindowRgn(hwnd, Some(combined), true) == 0 {
            let _ = DeleteObject(combined.into());
        }
    }
}

/// Clears any custom window region (restoring full-rectangle hit-testing & rendering for Flush Top mode).
pub fn clear_window_region(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::SetWindowRgn;
    unsafe {
        let _ = SetWindowRgn(hwnd, None, true);
    }
}

/// Creates a floating top-bar window (`WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`).
/// Creates a per-monitor 100% transparent DirectComposition desktop icon layer (`LumaShellDesktop`)
/// pinned strictly at `HWND_BOTTOM` (below all normal app windows, above `Progman`/`WorkerW`/Wallpaper Engine).
pub fn create_desktop_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("LumaShellDesktop");
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("LumaShell Desktop"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;
        let _ = SetWindowPos(
            hwnd,
            Some(windows::Win32::UI::WindowsAndMessaging::HWND_BOTTOM),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW,
        );
        Ok(hwnd)
    }
}

pub fn create_floating_bar_window(
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    no_redirection_bitmap: bool,
) -> Result<HWND, Win32Error> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("MyShellZeroBarWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        if no_redirection_bitmap {
            ex_style |= WS_EX_NOREDIRECTIONBITMAP;
        }

        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("MyShell TopBar"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd)
    }
}

/// Finds primary (`Shell_TrayWnd`) and all secondary (`Shell_SecondaryTrayWnd`) taskbars.
struct TaskbarEnumAccum {
    primaries: Vec<(HWND, i64)>,
    secondaries: Vec<HWND>,
}

pub fn find_all_taskbar_hwnds() -> (Option<HWND>, Vec<HWND>) {
    unsafe {
        let mut acc = TaskbarEnumAccum {
            primaries: Vec::new(),
            secondaries: Vec::new(),
        };
        let ptr = &mut acc as *mut TaskbarEnumAccum;
        let _ = EnumWindows(Some(enum_all_taskbars_cb), LPARAM(ptr as isize));
        // Pick the largest-area Shell_TrayWnd (avoiding 1x1 phantom placeholders from secondary explorer processes)
        // as `primary`, and include EVERY remaining Shell_TrayWnd in `secondaries` so hide_native_taskbars()
        // suppresses ALL of them unconditionally.
        acc.primaries.sort_by(|a, b| b.1.cmp(&a.1));
        let mut iter = acc.primaries.into_iter().map(|(h, _)| h);
        let primary = iter.next();
        let mut secondaries = acc.secondaries;
        secondaries.extend(iter);
        (primary, secondaries)
    }
}

unsafe extern "system" fn enum_all_taskbars_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    ffi_guard(BOOL(1), || unsafe {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            let acc = &mut *(lparam.0 as *mut TaskbarEnumAccum);
            if name == "Shell_TrayWnd" {
                let mut rc = RECT::default();
                let area = if GetWindowRect(hwnd, &mut rc).is_ok() {
                    let w = (rc.right - rc.left).max(0) as i64;
                    let h = (rc.bottom - rc.top).max(0) as i64;
                    let vis_bonus = if IsWindowVisible(hwnd).as_bool() { 1_000_000_000 } else { 0 };
                    w * h + vis_bonus
                } else {
                    0
                };
                acc.primaries.push((hwnd, area));
            } else if name == "Shell_SecondaryTrayWnd" {
                acc.secondaries.push(hwnd);
            }
        }
        BOOL(1)
    })
}

/// Captures `OriginalShellState` (taskbar visibility, auto-hide, per-monitor `rcWork`).
pub fn capture_original_shell_state(mode: ShellHostMode) -> OriginalShellState {
    unsafe {
        let (primary, secondaries) = find_all_taskbar_hwnds();
        let primary_visible = primary
            .map(|h| IsWindowVisible(h).as_bool())
            .unwrap_or(false);
        let device_for_hwnd = |h: HWND| -> String {
            let hmon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
                let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
                String::from_utf16_lossy(&info.szDevice[..end])
            } else {
                String::new()
            }
        };
        let secondary_vis: Vec<bool> = secondaries
            .iter()
            .map(|&h| IsWindowVisible(h).as_bool())
            .collect();
        let secondary_by_dev: Vec<(String, bool)> = secondaries
            .iter()
            .map(|&h| (device_for_hwnd(h), IsWindowVisible(h).as_bool()))
            .collect();
        let native_desktop_was_visible = crate::desktop::is_native_desktop_visible();

        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state_bits = SHAppBarMessage(ABM_GETSTATE, &mut abd);
        let taskbar_auto_hide = (state_bits & (ABS_AUTOHIDE as usize)) != 0;

        let mut work_areas: Vec<MonitorWorkAreaSnapshot> = Vec::new();
        let ptr = &mut work_areas as *mut Vec<MonitorWorkAreaSnapshot>;
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_work_area_cb),
            LPARAM(ptr as isize),
        );

        OriginalShellState {
            schema_version: 1,
            mode,
            explorer_was_running: primary.is_some(),
            primary_taskbar_visible: primary_visible,
            secondary_taskbars_visible: secondary_vis,
            secondary_taskbars_by_device: secondary_by_dev,
            native_desktop_was_visible,
            taskbar_auto_hide,
            monitor_work_areas: work_areas,
            consecutive_pure_boot_failures: 0,
            original_taskman_hwnd: get_taskman_window(),
        }
    }
}

unsafe extern "system" fn enum_monitor_work_area_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    ffi_guard(BOOL(1), || unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
            let end = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let device_name = String::from_utf16_lossy(&info.szDevice[..end]);
            let rc = info.monitorInfo.rcWork;
            let list = &mut *(lparam.0 as *mut Vec<MonitorWorkAreaSnapshot>);
            list.push(MonitorWorkAreaSnapshot {
                device_name,
                original_work_area: Rect {
                    left: rc.left,
                    top: rc.top,
                    right: rc.right,
                    bottom: rc.bottom,
                },
            });
        }
        BOOL(1)
    })
}

/// Sets Windows native taskbar auto-hide state via supported `SHAppBarMessage(ABM_SETSTATE)`.
/// Enabling `ABS_AUTOHIDE` while our shell is active ensures a restarted `explorer.exe`
/// initializes `Shell_TrayWnd` collapsed off-edge rather than flashing over apps.
pub fn set_taskbar_auto_hide(auto_hide: bool) {
    unsafe {
        let (primary, _) = find_all_taskbar_hwnds();
        let Some(hwnd) = primary else {
            return;
        };
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            lParam: LPARAM(if auto_hide { ABS_AUTOHIDE as isize } else { 0 }),
            ..Default::default()
        };
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

pub fn hide_native_taskbars() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RETRY_PENDING: AtomicBool = AtomicBool::new(false);
    let (primary, secondaries) = find_all_taskbar_hwnds();
    let mut suppressed_any = false;
    if let Some(h) = primary {
        suppress_taskbar_hwnd_async(h);
        suppressed_any = true;
    }
    for h in secondaries {
        suppress_taskbar_hwnd_async(h);
        suppressed_any = true;
    }
    // Explorer restarts on Win11 often re-show Shell_TrayWnd ~200ms after initial creation;
    // schedule one coalesced non-blocking re-hide pass to keep native taskbars suppressed.
    if suppressed_any && !RETRY_PENDING.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new()
            .name("luma-taskbar-rehide".into())
            .spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(260));
                let (p, secs) = find_all_taskbar_hwnds();
                if let Some(h) = p {
                    suppress_taskbar_hwnd_async(h);
                }
                for h in secs {
                    suppress_taskbar_hwnd_async(h);
                }
                RETRY_PENDING.store(false, Ordering::Release);
            });
    }
}

pub fn restore_original_shell_state(snap: &OriginalShellState) -> bool {
    let mut all_ok = true;
    // Restore native desktop visibility strictly according to the captured snapshot!
    crate::desktop::set_native_desktop_hidden(!snap.native_desktop_was_visible);
    // Restore any windows that held temporary WS_EX_LAYERED alpha (Aero Peek / transitions)
    for (raw_hwnd, orig_ex) in crate::recovery::load_and_clear_layered_guard() {
        peek_restore_window(HWND(raw_hwnd as *mut c_void), orig_ex);
    }
    if snap.original_taskman_hwnd != 0 {
        let _ = set_taskman_window(HWND(snap.original_taskman_hwnd as *mut c_void));
    }
    set_taskbar_auto_hide(snap.taskbar_auto_hide);
    unsafe {
        if snap.native_desktop_was_visible && !crate::desktop::is_native_desktop_visible() {
            all_ok = false;
            tracing::warn!("Native desktop view remained hidden after restore");
        }
        let (primary, secondaries) = find_all_taskbar_hwnds();
        if let Some(h) = primary {
            let cmd = if snap.primary_taskbar_visible {
                SW_SHOW
            } else {
                SW_HIDE
            };
            let _ = ShowWindow(h, cmd);
            if snap.primary_taskbar_visible && !IsWindowVisible(h).as_bool() {
                all_ok = false;
                tracing::warn!("Primary taskbar remained hidden after restore");
            }
        } else if snap.explorer_was_running && snap.primary_taskbar_visible {
            all_ok = false;
            tracing::warn!("Primary taskbar window missing during restore");
        }
        for (idx, h) in secondaries.into_iter().enumerate() {
            let hmon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            let dev_name = if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info.monitorInfo)).as_bool() {
                let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
                String::from_utf16_lossy(&info.szDevice[..end])
            } else {
                String::new()
            };
            let show = snap
                .secondary_taskbars_by_device
                .iter()
                .find(|(d, _)| !dev_name.is_empty() && d == &dev_name)
                .map(|(_, v)| *v)
                .or_else(|| snap.secondary_taskbars_visible.get(idx).copied())
                .unwrap_or(true);
            let _ = ShowWindow(h, if show { SW_SHOW } else { SW_HIDE });
        }
        for mon in &snap.monitor_work_areas {
            let mut rc = RECT {
                left: mon.original_work_area.left,
                top: mon.original_work_area.top,
                right: mon.original_work_area.right,
                bottom: mon.original_work_area.bottom,
            };
            if let Err(e) = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some((&mut rc as *mut RECT).cast::<c_void>()),
                SPIF_SENDCHANGE,
            ) {
                all_ok = false;
                tracing::warn!("SPI_SETWORKAREA restore failed for monitor {:?}: {e}", mon.device_name);
            }
        }
    }
    all_ok
}

pub fn register_top_appbar(hwnd: HWND, rc: Rect) -> Rect {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: WM_SHELL_APPBAR_CALLBACK,
            uEdge: 1, // ABE_TOP
            rc: RECT {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            },
            ..Default::default()
        };
        SHAppBarMessage(ABM_NEW, &mut abd);
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        SHAppBarMessage(ABM_SETPOS, &mut abd);
        Rect {
            left: abd.rc.left,
            top: abd.rc.top,
            right: abd.rc.right,
            bottom: abd.rc.bottom,
        }
    }
}

pub fn unregister_appbar(hwnd: HWND) {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

pub fn query_user_notification_state() -> shell_protocol::UserNotificationState {
    unsafe {
        match SHQueryUserNotificationState() {
            Ok(QUNS_NOT_PRESENT) => shell_protocol::UserNotificationState::NotPresent,
            Ok(QUNS_BUSY) => shell_protocol::UserNotificationState::Busy,
            Ok(QUNS_RUNNING_D3D_FULL_SCREEN) => {
                shell_protocol::UserNotificationState::RunningD3dFullScreen
            }
            Ok(QUNS_PRESENTATION_MODE) => shell_protocol::UserNotificationState::PresentationMode,
            Ok(QUNS_QUIET_TIME) => shell_protocol::UserNotificationState::QuietTime,
            Ok(QUNS_APP) => shell_protocol::UserNotificationState::App,
            Ok(QUNS_ACCEPTS_NOTIFICATIONS) | _ => {
                shell_protocol::UserNotificationState::AcceptsNotifications
            }
        }
    }
}


/// Reads the current Win32 Taskman window handle (`user32!GetTaskmanWindow`).
/// Saved before claiming `HSHELL_GETMINRECT` and restored losslessly on exit/recovery.
pub fn get_taskman_window() -> isize {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};
    unsafe {
        let Ok(hmod) = GetModuleHandleW(w!("user32.dll")) else {
            return 0;
        };
        let Some(proc) = GetProcAddress(hmod, s!("GetTaskmanWindow")) else {
            return 0;
        };
        let func: unsafe extern "system" fn() -> HWND = std::mem::transmute(proc);
        func().0 as isize
    }
}

/// Registers `hwnd` as the Win32 Taskman window (`user32!SetTaskmanWindow`) so Windows DWM
/// can query `HSHELL_GETMINRECT` for native minimize/restore animation target rects.
pub fn set_taskman_window(hwnd: HWND) -> bool {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};
    unsafe {
        let Ok(hmod) = GetModuleHandleW(w!("user32.dll")) else {
            return false;
        };
        let Some(proc) = GetProcAddress(hmod, s!("SetTaskmanWindow")) else {
            return false;
        };
        let func: unsafe extern "system" fn(HWND) -> windows::core::BOOL =
            std::mem::transmute(proc);
        func(hwnd).as_bool()
    }
}

/// Registers `hwnd` to receive `WM_SHELLHOOK` (`HSHELL_GETMINRECT`, etc.) notifications.
pub fn register_shell_hook_window(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::RegisterShellHookWindow;
    unsafe { RegisterShellHookWindow(hwnd).as_bool() }
}

/// Unregisters `hwnd` from shell hook notifications on clean exit.
pub fn deregister_shell_hook_window(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::DeregisterShellHookWindow;
    unsafe { DeregisterShellHookWindow(hwnd).as_bool() }
}

/// Returns the dynamic `WM_SHELLHOOK` message ID (`RegisterWindowMessageW("SHELLHOOK")`).
pub fn register_shellhook_message() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    use windows::core::w;
    unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) }
}


/// Process-wide single-instance mutex guard (P1 ②) preventing a second `shell-host` instance
/// from reading, restoring, or deleting the active instance's `recovery_state.json`.
pub struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            if !self.0.0.is_null() {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Acquires `Local\LumaShellHostSingleInstance`. Returns `None` if another instance is alive.
pub fn acquire_single_instance_mutex() -> Option<SingleInstanceGuard> {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, PCWSTR};
    unsafe {
        let Ok(hmod) = GetModuleHandleW(w!("kernel32.dll")) else {
            return None;
        };
        let Some(proc) = GetProcAddress(hmod, s!("CreateMutexW")) else {
            return None;
        };
        let func: unsafe extern "system" fn(*const c_void, i32, PCWSTR) -> HANDLE =
            std::mem::transmute(proc);
        let h = func(std::ptr::null(), 0, w!(r"Local\LumaShellHostSingleInstance"));
        if h.0.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(SingleInstanceGuard(h))
    }
}

pub unsafe extern "system" fn default_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    ffi_guard(LRESULT(0), || unsafe {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    })
}

/// Injects a single Windows media key tap (`VK_MEDIA_PREV_TRACK=0xB1`, `VK_MEDIA_PLAY_PAUSE=0xB3`, `VK_MEDIA_NEXT_TRACK=0xB0`).
pub fn send_media_key(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Native Win32 UI Automation (UIA) server-side provider for LumaShell top-level surfaces.
#[windows_core::implement(windows::Win32::UI::Accessibility::IRawElementProviderSimple)]
struct ShellUiaProvider {
    hwnd: HWND,
    role: crate::UiaWindowRole,
    name: String,
    automation_id: String,
}

impl windows::Win32::UI::Accessibility::IRawElementProviderSimple_Impl for ShellUiaProvider_Impl {
    fn ProviderOptions(
        &self,
    ) -> windows_core::Result<windows::Win32::UI::Accessibility::ProviderOptions> {
        use windows::Win32::UI::Accessibility::{
            ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
        };
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(
        &self,
        _patternid: windows::Win32::UI::Accessibility::UIA_PATTERN_ID,
    ) -> windows_core::Result<windows_core::IUnknown> {
        Err(windows_core::Error::empty())
    }

    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(
        &self,
        propertyid: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID,
    ) -> windows_core::Result<windows::Win32::System::Variant::VARIANT> {
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::UI::Accessibility::{
            UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId, UIA_FrameworkIdPropertyId,
            UIA_HasKeyboardFocusPropertyId, UIA_IsContentElementPropertyId,
            UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId,
            UIA_IsKeyboardFocusablePropertyId, UIA_LocalizedControlTypePropertyId,
            UIA_NamePropertyId,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        use windows_core::BSTR;

        let val = match propertyid {
            UIA_ControlTypePropertyId => VARIANT::from(self.role.control_type_id()),
            UIA_NamePropertyId => VARIANT::from(BSTR::from(self.name.as_str())),
            UIA_AutomationIdPropertyId => VARIANT::from(BSTR::from(self.automation_id.as_str())),
            UIA_LocalizedControlTypePropertyId => {
                VARIANT::from(BSTR::from(self.role.localized_control_type()))
            }
            UIA_FrameworkIdPropertyId => VARIANT::from(BSTR::from("LumaShell")),
            UIA_IsEnabledPropertyId => VARIANT::from(true),
            UIA_IsContentElementPropertyId => VARIANT::from(true),
            UIA_IsControlElementPropertyId => VARIANT::from(true),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(self.role.is_keyboard_focusable()),
            UIA_HasKeyboardFocusPropertyId => {
                let focused = unsafe { GetFocus() == self.hwnd };
                VARIANT::from(focused)
            }
            _ => VARIANT::default(),
        };
        Ok(val)
    }

    fn HostRawElementProvider(
        &self,
    ) -> windows_core::Result<windows::Win32::UI::Accessibility::IRawElementProviderSimple> {
        unsafe { windows::Win32::UI::Accessibility::UiaHostProviderFromHwnd(self.hwnd) }
    }
}

/// Handles `WM_GETOBJECT` for a LumaShell HWND, returning a native UIA `IRawElementProviderSimple`
/// when `lParam == UiaRootObjectId`. Returns `None` for non-UIA object queries so callers fall
/// through to `DefWindowProcW`.
pub fn handle_wm_getobject(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    role: crate::UiaWindowRole,
    dynamic_name: Option<&str>,
) -> Option<LRESULT> {
    use windows::Win32::UI::Accessibility::{
        IRawElementProviderSimple, UiaReturnRawElementProvider, UiaRootObjectId,
    };
    if (lparam.0 as i32) != UiaRootObjectId {
        return None;
    }
    let name = dynamic_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| role.default_name())
        .to_string();
    let provider: IRawElementProviderSimple = ShellUiaProvider {
        hwnd,
        role,
        name,
        automation_id: role.automation_id().to_string(),
    }
    .into();
    let res = unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) };
    Some(res)
}

/// Positions the Windows IME composition & candidate window at `(x_px, y_px)` in physical client
/// coordinates of `hwnd` using `imm32.dll` (`ImmSetCompositionWindow` + `ImmSetCandidateWindow`).
pub fn set_ime_caret_position(hwnd: HWND, x_px: i32, y_px: i32, line_height_px: i32) -> bool {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress, LoadLibraryA};
    use windows::core::s;

    #[repr(C)]
    struct CompositionForm {
        dw_style: u32,
        pt_current_pos: POINT,
        rc_area: RECT,
    }
    #[repr(C)]
    struct CandidateForm {
        dw_index: u32,
        dw_style: u32,
        pt_current_pos: POINT,
        rc_area: RECT,
    }
    type ImmGetContextFn = unsafe extern "system" fn(HWND) -> isize;
    type ImmReleaseContextFn = unsafe extern "system" fn(HWND, isize) -> i32;
    type ImmSetCompositionWindowFn = unsafe extern "system" fn(isize, *const CompositionForm) -> i32;
    type ImmSetCandidateWindowFn = unsafe extern "system" fn(isize, *const CandidateForm) -> i32;

    const CFS_POINT: u32 = 0x0002;
    const CFS_CANDIDATEPOS: u32 = 0x0040;
    const CFS_EXCLUDE: u32 = 0x0080;

    unsafe {
        let Ok(hmod) = GetModuleHandleA(s!("imm32.dll")).or_else(|_| LoadLibraryA(s!("imm32.dll")))
        else {
            return false;
        };
        let (Some(p_get), Some(p_rel), Some(p_comp), Some(p_cand)) = (
            GetProcAddress(hmod, s!("ImmGetContext")),
            GetProcAddress(hmod, s!("ImmReleaseContext")),
            GetProcAddress(hmod, s!("ImmSetCompositionWindow")),
            GetProcAddress(hmod, s!("ImmSetCandidateWindow")),
        ) else {
            return false;
        };
        let imm_get: ImmGetContextFn = std::mem::transmute(p_get);
        let imm_rel: ImmReleaseContextFn = std::mem::transmute(p_rel);
        let imm_comp: ImmSetCompositionWindowFn = std::mem::transmute(p_comp);
        let imm_cand: ImmSetCandidateWindowFn = std::mem::transmute(p_cand);

        let himc = imm_get(hwnd);
        if himc == 0 {
            return false;
        }
        let pt = POINT { x: x_px.max(0), y: y_px.max(0) };
        let lh = line_height_px.max(16);
        let comp = CompositionForm {
            dw_style: CFS_POINT,
            pt_current_pos: pt,
            rc_area: RECT::default(),
        };
        let ok = imm_comp(himc, &comp) != 0;
        let cand_pos = CandidateForm {
            dw_index: 0,
            dw_style: CFS_CANDIDATEPOS,
            pt_current_pos: pt,
            rc_area: RECT::default(),
        };
        let _ = imm_cand(himc, &cand_pos);
        let cand_ex = CandidateForm {
            dw_index: 0,
            dw_style: CFS_EXCLUDE,
            pt_current_pos: pt,
            rc_area: RECT {
                left: pt.x,
                top: (pt.y - lh).max(0),
                right: pt.x + 2,
                bottom: pt.y + 4,
            },
        };
        let _ = imm_cand(himc, &cand_ex);
        let _ = imm_rel(hwnd, himc);
        ok
    }
}
