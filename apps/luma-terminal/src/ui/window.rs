use super::*;

fn cancel_preedit_for(msg:u32, wp:usize) -> bool {
    matches!(msg, WM_KILLFOCUS | WM_CANCELMODE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK
        | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN
        | WM_XBUTTONDOWN | WM_INPUTLANGCHANGE | WM_CLOSE)
        || (msg == WM_ACTIVATEAPP && wp == 0)
        || (msg == WM_KEYDOWN && wp == VK_ESCAPE.0 as usize)
}

thread_local! {
    static COMPOSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn cancel_preedit(hwnd: HWND) -> bool {
    let active = COMPOSING.replace(false);
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() { return false; }
        let pending = active || ImmGetCompositionStringW(context,GCS_COMPSTR,None,0)>0;
        let cancelled = pending && ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0).as_bool();
        let _ = ImmReleaseContext(hwnd,context);
        if pending {
            tracing::debug!(cancelled,"terminal_ime_cancel");
            let _ = InvalidateRect(Some(hwnd),None,false);
        }
        cancelled
    }
}

#[test]
fn ime_cancels_on_new_target_not_while_typing() {
    for msg in [WM_LBUTTONDOWN,WM_RBUTTONDOWN,WM_KILLFOCUS,WM_CANCELMODE,WM_NCLBUTTONDOWN,WM_ACTIVATEAPP] {
        assert!(cancel_preedit_for(msg,0));
    }
    for msg in [WM_CHAR,WM_IME_CHAR,WM_IME_COMPOSITION,WM_IME_ENDCOMPOSITION,WM_MOUSEMOVE,WM_LBUTTONUP,WM_SETFOCUS] {
        assert!(!cancel_preedit_for(msg,0));
    }
    assert!(cancel_preedit_for(WM_KEYDOWN,VK_ESCAPE.0 as usize));
    assert!(!cancel_preedit_for(WM_KEYDOWN,VK_RETURN.0 as usize));
}

const WM_MOUSELEAVE: u32 = 0x02a3;
const FONT_CHANGED: u32 = WM_APP + 0x44a;

#[derive(Default)]
struct FontRefresh {
    pending: bool,
    task: Option<std::sync::mpsc::Receiver<std::result::Result<String, String>>>,
}

thread_local! {
    static FONT_REFRESH: std::cell::RefCell<FontRefresh> = Default::default();
}

impl FontRefresh {
    fn poll(&mut self, editing: bool) -> Option<String> {
        if editing {
            if self.task.take().is_some() {
                self.pending = true;
            }
            return None;
        }
        if let Some(task) = &self.task {
            let result = match task.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(_) => Err("字体刷新任务未完成".to_string()),
                Ok(result) => result,
            };
            self.task = None;
            if !self.pending {
                return result.map_err(|reason| tracing::warn!(%reason, "终端字体刷新失败")).ok();
            }
        }
        if std::mem::take(&mut self.pending) {
            let (tx, rx) = std::sync::mpsc::channel();
            match std::thread::Builder::new().name("terminal-font".into()).spawn(move || {
                let _ = tx.send(Prefs::saved_family());
            }) {
                Ok(_) => self.task = Some(rx),
                Err(error) => tracing::warn!(%error, "终端字体刷新任务启动失败"),
            }
        }
        None
    }
}

#[cfg(test)]
mod font_refresh_tests {
    use super::FontRefresh;

    #[test]
    fn deferred_refresh_discards_stale_results_while_editing() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok("old".to_owned())).unwrap();
        let mut refresh = FontRefresh {
            pending: false,
            task: Some(rx),
        };
        assert!(refresh.poll(true).is_none());
        assert!(refresh.pending && refresh.task.is_none());
        assert!(refresh.poll(true).is_none());
        assert!(refresh.pending && refresh.task.is_none());
    }

    #[test]
    fn font_result_is_consumed_only_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok("Consolas".to_owned())).unwrap();
        let mut refresh = FontRefresh {
            pending: false,
            task: Some(rx),
        };
        assert_eq!(refresh.poll(false).as_deref(), Some("Consolas"));
        assert!(refresh.poll(false).is_none());
    }
}

#[cfg(test)]
#[test]
#[ignore = "虚拟机中演示菜单动画"]
fn menu_fixture_window(){
    assert_eq!(std::env::var("LUMA_MENU_DEMO").as_deref(),Ok("guest-fixture"));
    crate::bridge::menu_fixture();
    run(Shell::PowerShell,std::env::current_dir().unwrap(),Some((10,10))).unwrap();
}

pub fn run(shell: Shell, cwd: PathBuf, pos: Option<(i32, i32)>) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        luma_ui::set_os_reduce_motion(!(cfg!(test) && std::env::var("LUMA_MENU_DEMO").as_deref()==Ok("guest-fixture")) && luma_ui::motion::query_os_reduce_motion());
        let class = w!("LumaTerminalWindow");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: luma_ui::application_icon().unwrap_or_default(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let snapshot = handoff::Snapshot::receive()?;
        let scale = GetDpiForSystem() as f32 / 96.;
        let win_w = ((1100. * scale) as i32).min(GetSystemMetrics(SM_CXSCREEN) * 9 / 10);
        let win_h = ((700. * scale) as i32).min(GetSystemMetrics(SM_CYSCREEN) * 8 / 10);
        let (win_x, win_y) = if snapshot.is_none()
            && let Some((px, py)) = pos
        {
            let mut m = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONEAREST),
                &mut m,
            )
            .as_bool()
            {
                let max_x = (m.rcWork.right - win_w).max(m.rcWork.left);
                let max_y = (m.rcWork.bottom - win_h).max(m.rcWork.top);
                (px.clamp(m.rcWork.left, max_x), py.clamp(m.rcWork.top, max_y))
            } else {
                (px, py)
            }
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        };
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("Luma 终端"),
            WS_OVERLAPPEDWINDOW,
            win_x,
            win_y,
            win_w,
            win_h,
            None,
            None,
            Some(instance),
            None,
        )?;
        if let Some(state) = &snapshot {
            state.position(hwnd)?;
        }
        luma_ui::set_window_icons(hwnd);
        let app = App::new(hwnd, shell, cwd, snapshot.as_ref())?;
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        if SetTimer(Some(hwnd), 1, 10, None) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        // 新界面完成接入并得到宿主确认后再显示。
        crate::bridge::view_ready();
        crate::watch::start(hwnd);
        let mode = snapshot.as_ref().map_or_else(
            || match crate::delegation::show_mode() {
                Some(2 | 6 | 7 | 11) => SW_SHOWMINNOACTIVE,
                Some(3) => SW_SHOWMAXIMIZED,
                Some(4 | 8) => SW_SHOWNOACTIVATE,
                _ => SW_SHOW,
            },
            handoff::Snapshot::show_mode,
        );
        let _ = ShowWindow(hwnd, mode);
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            if result == 0 {
                break;
            }
            if result < 0 {
                return Err(windows::core::Error::from_thread());
            }
            let is_system_alt = msg.message == WM_SYSKEYDOWN
                && matches!(msg.wParam.0, 0x09 | 0x20 | 0x73)
                && GetKeyState(VK_CONTROL.0 as i32) >= 0;
            if msg.hwnd == hwnd
                && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                && !is_system_alt
            {
                if DispatchMessageW(&msg).0 == 0 {
                    let _ = TranslateMessage(&msg);
                }
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

fn hit(a: &App, lp: LPARAM) -> u32 {
    let mut p = point(lp);
    unsafe {
        let _ = ScreenToClient(a.hwnd, &mut p);
    }
    let (x, y) = (p.x as f32 / a.scale, p.y as f32 / a.scale);
    if !a.title.maximized {
        match (x < 6., x >= a.w - 6., y < 5., y >= a.h - 6.) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, _, _, _) => return HTLEFT,
            (_, true, _, _) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (_, _, _, true) => return HTBOTTOM,
            _ => {}
        }
    }
    if y < HEAD
        && a.title.hit_test(a.header(), x, y).is_none()
        && !a.profile().contains(x, y)
        && a.tab_at(x, y).is_none()
    {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use luma_ui::touch::{self, Mode};
    if let Some(result) = touch::handle(hwnd, msg, wp, lp, Mode::Scroll) { return result; }
    unsafe {
        // 交接中继续处理输出与绘制，冻结旧窗口的交互和会话变更。
        if luma_ui::theme::colors_changed(msg) {
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        // 在借用界面状态前结束合成，允许输入法同步发送结束消息。
        if msg == WM_IME_ENDCOMPOSITION { COMPOSING.set(false); }
        if cancel_preedit_for(msg,wp.0) && cancel_preedit(hwnd) && msg == WM_KEYDOWN {
            return LRESULT(0);
        }
        if crate::bridge::switching()
            && matches!(msg,
                WM_KEYFIRST..=WM_KEYLAST | WM_MOUSEFIRST..=WM_MOUSELAST
                | WM_NCLBUTTONDOWN..=WM_NCXBUTTONDBLCLK
                | WM_CLOSE | WM_SYSCOMMAND | WM_COPYDATA | WM_CONTEXTMENU
                | WM_IME_CHAR | WM_IME_COMPOSITION | WM_IME_STARTCOMPOSITION | WM_PASTE
            )
        {
            return LRESULT(0);
        }
        match msg {
            crate::commands::REQUEST_ID => {
                let id = std::env::var("LUMA_WINDOW_ID")
                    .ok()
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or_default();
                return LRESULT(id as isize);
            }
            WM_NCCALCSIZE | WM_ERASEBKGND => return LRESULT(0),
            WM_GETMINMAXINFO => {
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd).max(96);
                info.ptMinTrackSize = POINT {
                    x: (630 * dpi / 96) as i32,
                    y: (320 * dpi / 96) as i32,
                };
                let mut m = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m)
                    .as_bool()
                {
                    info.ptMaxPosition = POINT {
                        x: m.rcWork.left - m.rcMonitor.left,
                        y: m.rcWork.top - m.rcMonitor.top,
                    };
                    info.ptMaxSize = POINT {
                        x: m.rcWork.right - m.rcWork.left,
                        y: m.rcWork.bottom - m.rcWork.top,
                    };
                }
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                luma_ui::set_window_icons(hwnd);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                return LRESULT(0);
            }
            WM_CLOSE => {
                let approved = APP.with(|c| {
                    let Ok(mut state) = c.try_borrow_mut() else {
                        return false;
                    };
                    let Some(a) = state.as_mut() else { return true };
                    if !a.approved {
                        a.ask_close(confirm::Target::Window);
                    }
                    a.approved
                });
                if !approved {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return LRESULT(0);
                }
                crate::bridge::closing();
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_DESTROY => {
                let _ = KillTimer(Some(hwnd), 1);
                APP.with(|cell| {
                    cell.borrow_mut().take();
                });
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        let res = APP.with(|cell| {
            let mut state = cell.try_borrow_mut().ok()?;
            let a = state.as_mut()?;
            let p = point(lp);
            let (x, y) = (p.x as f32 / a.scale, p.y as f32 / a.scale);
            if matches!(
                msg,
                WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS
            ) {
                a.ripples.release_all();
            }
            match msg {
                WM_COPYDATA => {
                    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
                    let Some(data) = (lp.0 as *const COPYDATASTRUCT).as_ref() else {
                        return Some(LRESULT(0));
                    };
                    if data.lpData.is_null() {
                        return Some(LRESULT(0));
                    }
                    if data.dwData == crate::merge::MERGE_TAB_MAGIC {
                        let bytes = std::slice::from_raw_parts(
                            data.lpData as *const u8,
                            data.cbData as usize,
                        );
                        let Some(payload) = crate::merge::MergeTabPayload::from_bytes(bytes) else {
                            return Some(LRESULT(0));
                        };
                        let result = a.merge_incoming_tab(payload);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return Some(LRESULT(result));
                    }
                    if data.dwData != crate::commands::MAGIC
                        || data.cbData as usize > crate::commands::LIMIT
                    {
                        return Some(LRESULT(0));
                    }
                    let bytes =
                        std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
                    let Ok(cmd) = serde_json::from_slice(bytes) else {
                        return Some(LRESULT(0));
                    };
                    let result = a.execute_command(cmd);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return Some(LRESULT(result));
                }
                WM_NCHITTEST => return Some(LRESULT(hit(a, lp) as isize)),
                WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 => {
                    let mut at = POINT::default();
                    if !a.overlay()
                        && GetCursorPos(&mut at).is_ok()
                        && ScreenToClient(hwnd, &mut at).as_bool()
                        && let Some(axis) =
                            a.divider_at(at.x as f32 / a.scale, at.y as f32 / a.scale)
                    {
                        let name = if axis == Axis::Columns {
                            IDC_SIZEWE
                        } else {
                            IDC_SIZENS
                        };
                        SetCursor(LoadCursorW(None, name).ok());
                        return Some(LRESULT(1));
                    }
                    return None;
                }
                WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => {
                    a.cancel_tab_menu();
                    a.cancel_close_pointer();
                    a.cancel_paste_pointer();
                    if let Err(e) = a.resize() {
                        tracing::warn!(error=%e,"调整画布失败");
                    }
                }
                FONT_CHANGED if wp.0 == 0 && lp.0 == 0 => {
                    FONT_REFRESH.with_borrow_mut(|refresh| refresh.pending = true);
                    return Some(LRESULT(0));
                }
                WM_TIMER if wp.0 == 1 => {
                    let mut refreshed = false;
                    if let Some(name) = FONT_REFRESH.with_borrow_mut(|r| r.poll(a.settings.is_some()))
                        && name != a.prefs.font_family
                    {
                        a.prefs.font_family = name;
                        a.surface = None;
                        if let Err(error) = a.resize() {
                            tracing::warn!(%error, "终端字体应用失败");
                        } else {
                            tracing::debug!("终端字体已刷新");
                        }
                        refreshed = true;
                    }
                    if (!a.poll() && !refreshed) || IsIconic(hwnd).as_bool() {
                        return Some(LRESULT(0));
                    }
                }
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let _ = BeginPaint(hwnd, &mut ps);
                    if let Err(e) = a.paint() {
                        tracing::warn!(error=%e,"画布绘制失败");
                        a.surface = None;
                    }
                    let _ = EndPaint(hwnd, &ps);
                    return Some(LRESULT(0));
                }
                WM_SETFOCUS => {
                    a.window_focus(true);
                    a.cursor = true;
                }
                WM_KILLFOCUS => {
                    a.cancel_close_pointer();
                    a.cancel_settings_pointer();
                    a.cancel_tab_menu();
                    a.cancel_gesture();
                    a.window_focus(false);
                    a.menu = false;
                    a.surrogate = None;
                    a.dismiss_paste();
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let is_system_alt = msg == WM_SYSKEYDOWN
                        && matches!(wp.0, 0x09 | 0x20 | 0x73)
                        && GetKeyState(VK_CONTROL.0 as i32) >= 0;
                    if is_system_alt {
                        return None;
                    }
                    if !a.key(wp.0 as u32, lp.0 & (1 << 30) != 0) {
                        return Some(LRESULT(0));
                    }
                    a.sync_titles();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return Some(LRESULT(1));
                }
                WM_PASTE if a.focus && !a.overlay() && !a.menu && a.pending.is_none() && !a.gesturing() => {
                    a.request_paste();
                }
                WM_CHAR => {
                    a.character(wp.0 as u16, false);
                    return Some(LRESULT(0));
                }
                WM_SYSCHAR => {
                    if wp.0 == 0x20 {
                        return None;
                    }
                    a.character(wp.0 as u16, true);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return Some(LRESULT(0));
                }
                WM_IME_STARTCOMPOSITION => {
                    COMPOSING.set(true);
                    let (r, c) = a.active().parser.screen().cursor_position();
                    let pane = a.active_rect();
                    let pt = POINT {
                        x: ((pane.x + LEFT + c as f32 * a.dx()) * a.scale) as i32,
                        y: ((pane.y + TOP - HEAD + r as f32 * a.dy()) * a.scale) as i32,
                    };
                    let pt = if let Some((x, y)) = a.rename_point() {
                        POINT {
                            x: (x * a.scale) as i32,
                            y: (y * a.scale) as i32,
                        }
                    } else {
                        pt
                    };
                    let im = ImmGetContext(hwnd);
                    if !im.is_invalid() {
                        let _ = ImmSetCompositionWindow(
                            im,
                            &COMPOSITIONFORM {
                                dwStyle: CFS_POINT,
                                ptCurrentPos: pt,
                                ..Default::default()
                            },
                        );
                        let _ = ImmReleaseContext(hwnd, im);
                    }
                    return None;
                }
                WM_LBUTTONDOWN => a.click(x, y),
                WM_RBUTTONUP
                    if a.confirm.target.is_none()
                        && a.settings.is_none()
                        && a.pending.is_none() =>
                {
                    a.right_click(x, y);
                }
                WM_LBUTTONUP if a.confirm.target.is_some() => a.confirm_release(x, y),
                WM_CAPTURECHANGED if a.confirm.target.is_some() => a.cancel_close_pointer(),
                WM_LBUTTONUP if a.pending.is_some() => a.paste_release(x, y),
                WM_CAPTURECHANGED if a.pending.is_some() => a.cancel_paste_pointer(),
                WM_MBUTTONUP if !a.overlay() && a.pending.is_none() => {
                    if let Some(TabBarHitKind::Select(i) | TabBarHitKind::Close(i)) = a.tab_at(x, y)
                    {
                        a.close(i)
                    }
                }
                WM_MOUSEWHEEL if a.overlay() => {
                    if a.confirm.target.is_none()
                        && let Some(page) = &mut a.settings
                    {
                        page.wheel((wp.0 >> 16) as i16 as i32)
                    } else if a.tab_overlay() {
                        let mut at = p;
                        let _ = ScreenToClient(hwnd, &mut at);
                        let delta = (wp.0 >> 16) as i16 as f32;
                        a.tab_wheel(at.x as f32 / a.scale, at.y as f32 / a.scale, -delta * 31. / 120.);
                    }
                }
                WM_LBUTTONUP if a.overlay() => {
                    if a.confirm.target.is_none() && a.settings.is_some() {
                        a.settings_release(x, y);
                    } else if a.confirm.target.is_none() && a.tab_overlay() {
                        a.tab_release(x, y);
                    }
                }

                WM_MOUSEMOVE => {
                    if a.hovered.is_none() {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            ..Default::default()
                        };
                        let _ = TrackMouseEvent(&mut track);
                    }
                    if a.confirm.target.is_some() {
                        a.confirm_move(x, y);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return Some(LRESULT(0));
                    }
                    if a.pending.is_some() {
                        a.paste_move(x, y);
                        a.hovered = Some((x, y));
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return Some(LRESULT(0));
                    }
                    if a.overlay() {
                        if a.confirm.target.is_none() {
                            if let Some(page) = &mut a.settings {
                                page.pointer_move(x, y);
                            } else {
                                a.tab_hover(x, y);
                            }
                        }
                        a.hovered = Some((x, y));
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return Some(LRESULT(0));
                    }
                    let repaint = y < HEAD
                        || a.hovered.is_some_and(|(_, prev)| prev < HEAD)
                        || a.menu
                        || a.selecting
                        || a.tabs.dragging_idx.is_some()
                        || a.scrollbar.dragging()
                        || a.resizing_pane
                        || a.divider_at(x, y).is_some()
                        || a.hovered
                            .is_some_and(|(lx, ly)| a.divider_at(lx, ly).is_some());
                    a.mouse_move(x, y);
                    if !repaint {
                        return Some(LRESULT(0));
                    }
                }
                WM_MOUSELEAVE => {
                    a.tab_hover(-1., -1.);
                    a.confirm_leave();
                    a.paste_leave();
                    a.hovered = None;
                    if let Some(p) = &mut a.settings {
                        p.leave()
                    }
                }
                WM_CANCELMODE => {
                    a.cancel_tab_menu();
                    a.cancel_close_pointer();
                    a.cancel_paste_pointer();
                    a.cancel_settings_pointer();
                    a.cancel_gesture();
                    a.menu = false;
                }
                WM_CAPTURECHANGED if a.tab_overlay() => {
                    a.cancel_tab_menu();
                }
                WM_CAPTURECHANGED if a.settings.is_some() => {
                    a.cancel_settings_pointer();
                }
                WM_LBUTTONUP | WM_CAPTURECHANGED => {
                    if msg == WM_LBUTTONUP
                        && (a.scrollbar.dragging()
                            || a.resizing_pane
                            || a.selecting
                            || a.reporting.is_some()
                            || a.tabs.dragging_idx.is_some())
                    {
                        a.mouse_move(x, y);
                    }
                    a.release(msg == WM_LBUTTONUP);
                    if msg == WM_LBUTTONUP && GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                }
                WM_MOUSEWHEEL if a.menu => {
                    let mut at=p;
                    let _=ScreenToClient(hwnd,&mut at);
                    a.profile_menu.handle_wheel(at.x as f32/a.scale,at.y as f32/a.scale,(wp.0>>16) as i16 as f32*0.5);
                }
                WM_MOUSEWHEEL => {
                    if a.pending.is_some() || a.menu || a.gesturing() {
                        return Some(LRESULT(0));
                    }
                    let delta = (wp.0 >> 16) as i16 as i32;
                    let mut at = p;
                    let _ = ScreenToClient(hwnd, &mut at);
                    if let Some(lines) = touch::scroll_lines(hwnd, a.dy()) {
                        // 触摸平移只读历史，避免向前台会话发送滚轮或按键。
                        let x = at.x as f32 / a.scale;
                        let y = at.y as f32 / a.scale;
                        if let Some((id, _)) = a.panes().into_iter().find(|(_, pane)| pane.w > 0. && pane.contains(x, y))
                            && let Some(term) = a.terms.get_mut(&id)
                            && !term.parser.screen().alternate_screen()
                        {
                            if lines != 0 {
                                let old = term.parser.screen().scrollback();
                                term.scroll(lines);
                                if old == term.parser.screen().scrollback() { touch::stop_scroll(hwnd); }
                            }
                        } else { touch::stop_scroll(hwnd); }
                    } else if delta == 0 {
                        return Some(LRESULT(0));
                    } else if (at.y as f32) < HEAD * a.scale {
                        let n = a.tabs.tabs.len();
                        let i = a.tabs.active_idx;
                        a.activate(if delta < 0 {
                            (i + 1) % n
                        } else {
                            (i + n - 1) % n
                        });
                    } else if wp.0 & 8 != 0 {
                        a.zoom(delta.signum() as f32);
                    } else {
                        a.wheel(delta, at.x as f32 / a.scale, at.y as f32 / a.scale, wp.0 & 4 != 0);
                    }
                }
                _ => return None,
            }
            if matches!(
                msg,
                WM_LBUTTONDOWN
                    | WM_CHAR
                    | WM_LBUTTONUP
                    | WM_RBUTTONUP
                    | WM_MBUTTONUP
                    | WM_MOUSEWHEEL
            ) {
                a.sync_titles();
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            Some(LRESULT(0))
        });
        res.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
    }
}
