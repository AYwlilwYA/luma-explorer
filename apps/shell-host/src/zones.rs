use shell_protocol::{MonitorId, MonitorInfo, Rect};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    Launcher,
    Controls,
    Notifications,
    Clock,
}

#[derive(Default)]
pub struct Dwell {
    current: Option<(MonitorId, Corner, Instant, bool)>,
}

fn inside(r: Rect, (x, y): (i32, i32)) -> bool {
    r.left <= x && x < r.right && r.top <= y && y < r.bottom
}

impl Dwell {
    pub fn update<'a>(
        &mut self,
        now: Instant,
        cursor: (i32, i32),
        blocked: bool,
        monitors: impl Iterator<Item = (&'a MonitorInfo, bool)> + Clone,
    ) -> Option<(usize, Corner)> {
        let candidate = monitors
            .clone()
            .enumerate()
            .find_map(|(idx, (m, fullscreen))| {
                let b = m.bounds;
                if !inside(b, cursor) || fullscreen {
                    return None;
                }
                let size = ((m.dpi.clamp(96, 768) + 12) / 24) as i32;
                let left = cursor.0 < b.left + size;
                let top = cursor.1 < b.top + size;
                if (!left && cursor.0 < b.right - size) || (!top && cursor.1 < b.bottom - size) {
                    return None;
                }
                let x = if left { b.left } else { b.right - 1 };
                let y = if top { b.top } else { b.bottom - 1 };
                let shared = monitors.clone().any(|(other, _)| {
                    let r = other.bounds;
                    other.id != m.id
                        && r.left <= x + size
                        && r.right > x - size
                        && r.top <= y + size
                        && r.bottom > y - size
                });
                if shared {
                    return None;
                }
                let corner = match (left, top) {
                    (true, true) => Corner::Launcher,
                    (false, true) => Corner::Controls,
                    (true, false) => Corner::Notifications,
                    (false, false) => Corner::Clock,
                };
                Some((idx, m.id, corner))
            });
        let Some((idx, id, corner)) = candidate else {
            self.current = None;
            return None;
        };
        if let Some((mid, previous, since, fired)) = &mut self.current
            && *mid == id
            && *previous == corner
        {
            if blocked {
                *since = now;
            }
            if !*fired && now.saturating_duration_since(*since) >= Duration::from_millis(600) {
                *fired = true;
                return Some((idx, corner));
            }
        } else {
            self.current = Some((id, corner, now, false));
        }
        None
    }
}

fn snap_target(work: Rect, pos: (i32, i32), raw: Rect, frame: Rect) -> Option<Rect> {
    if work.width() < 2 || work.height() < 2 || raw.is_empty() || frame.is_empty() {
        return None;
    }
    let mut r = work;
    let cx = work.left + work.width() / 2;
    let cy = work.top + work.height() / 2;
    if pos.0 < cx {
        r.right = cx;
    } else {
        r.left = cx;
    }
    let band = work.height() / 4;
    if pos.1 < work.top + band {
        r.bottom = cy;
    } else if pos.1 >= work.bottom - band {
        r.top = cy;
    }
    r.left -= (frame.left - raw.left).clamp(0, 64);
    r.top -= (frame.top - raw.top).clamp(0, 64);
    r.right += (raw.right - frame.right).clamp(0, 64);
    r.bottom += (raw.bottom - frame.bottom).clamp(0, 64);
    Some(r)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Drag {
    id: (isize, u32, u32),
    raw: Rect,
    dpi: u32,
}

impl Drag {
    fn moved(self, end: Self, shift: bool, cancelled: bool) -> bool {
        let delta = self
            .raw
            .left
            .abs_diff(end.raw.left)
            .max(self.raw.top.abs_diff(end.raw.top));
        if !shift || cancelled || self.id != end.id || delta < 8 {
            return false;
        }
        let unchanged = |a: i32, b: i32| {
            a == b
                || (self.dpi != end.dpi
                    && ((a as i64 * end.dpi as i64) - (b as i64 * self.dpi as i64)).abs()
                        <= self.dpi as i64 * 2)
        };
        unchanged(self.raw.width(), end.raw.width())
            && unchanged(self.raw.height(), end.raw.height())
    }
}

#[cfg(windows)]
pub mod win {
    use super::*;
    use platform_win32::{
        log_input_event, read_window_pid_tid, read_window_rect, read_window_visible_bounds,
    };
    use std::cell::Cell;
    use windows::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MENU,
                VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    };

    thread_local! {
        static START: Cell<Option<Drag>> = const { Cell::new(None) };
    }

    pub struct SnapHook(HWINEVENTHOOK);

    impl SnapHook {
        pub fn install() -> Option<Self> {
            let h = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_MOVESIZESTART,
                    EVENT_SYSTEM_MOVESIZEEND,
                    None,
                    Some(on_move),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if h.is_invalid() {
                log_input_event("zones", "hook failed");
                None
            } else {
                Some(Self(h))
            }
        }
    }

    impl Drop for SnapHook {
        fn drop(&mut self) {
            unsafe {
                let _ = UnhookWinEvent(self.0);
            }
            let _ = START.try_with(|s| s.set(None));
        }
    }

    pub fn cursor() -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe {
            GetCursorPos(&mut pt).ok()?;
        }
        Some((pt.x, pt.y))
    }

    fn held(key: VIRTUAL_KEY) -> bool {
        unsafe { GetAsyncKeyState(key.0.into()) < 0 }
    }

    fn sample(hwnd: HWND) -> Option<(Drag, Rect, Rect)> {
        unsafe {
            if hwnd != GetForegroundWindow()
                || IsZoomed(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || !platform_win32::is_taskbar_eligible_window(hwnd)
                || platform_win32::is_desktop_or_shell_window(hwnd)
                || GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & (WS_THICKFRAME.0 | WS_DISABLED.0)
                    != WS_THICKFRAME.0
            {
                return None;
            }
            let (x, y) = cursor()?;
            let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(m, &mut info).as_bool() {
                return None;
            }
            let rect = |r: windows::Win32::Foundation::RECT| Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            };
            let frame = read_window_visible_bounds(hwnd);
            if frame.covers(&rect(info.rcMonitor), 1) {
                return None;
            }
            let (pid, tid) = read_window_pid_tid(hwnd);
            if pid == 0 || tid == 0 {
                return None;
            }
            let drag = Drag {
                id: (hwnd.0 as isize, pid, tid),
                raw: read_window_rect(hwnd),
                dpi: GetDpiForWindow(hwnd).max(96),
            };
            Some((drag, frame, rect(info.rcWork)))
        }
    }

    unsafe extern "system" fn on_move(
        _: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        let _ = std::panic::catch_unwind(|| {
            let previous = START.with(Cell::take);
            if !held(VK_SHIFT)
                || [VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN]
                    .into_iter()
                    .any(held)
            {
                return;
            }
            if event == EVENT_SYSTEM_MOVESIZESTART {
                if held(VK_LBUTTON)
                    && let Some((start, _, _)) = sample(hwnd)
                {
                    START.with(|s| s.set(Some(start)));
                }
                return;
            }
            let Some(start) = previous else { return };
            let Some((end, frame, work)) = sample(hwnd) else {
                return;
            };
            if !start.moved(end, held(VK_SHIFT), held(VK_ESCAPE) || held(VK_LBUTTON)) {
                return;
            }
            let Some(pos) = cursor() else { return };
            let Some(r) = snap_target(work, pos, end.raw, frame) else {
                return;
            };
            let ok = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                )
            }
            .is_ok();
            log_input_event("zones", if ok { "snap queued" } else { "snap failed" });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }
    fn monitor(id: u64, bounds: Rect, dpi: u32) -> MonitorInfo {
        MonitorInfo {
            id: MonitorId(id),
            bounds,
            work_area: bounds,
            dpi,
            device_name: String::new(),
            is_primary: id == 1,
        }
    }

    #[test]
    fn zones_are_opt_in_in_older_configs() {
        let cfg = shell_protocol::ShellConfig::default();
        let mut value = serde_json::to_value(&cfg).unwrap();
        for key in ["snap_zones", "hot_corners"] {
            assert_eq!(value[key], false);
            value.as_object_mut().unwrap().remove(key);
        }
        let read: shell_protocol::ShellConfig = serde_json::from_value(value).unwrap();
        assert!(!read.snap_zones && !read.hot_corners);
    }

    #[test]
    fn dwell_respects_dpi_drag_fullscreen_and_one_shot() {
        let m = monitor(1, rect(-1920, -1080, 0, 0), 192);
        let mut state = Dwell::default();
        let start = Instant::now();
        let mut step = |ms, p, blocked, full| {
            state.update(
                start + Duration::from_millis(ms),
                p,
                blocked,
                [(&m, full)].into_iter(),
            )
        };
        let p = (-8, -8);
        assert_eq!(step(0, p, false, true), None);
        assert_eq!(step(700, p, false, true), None);
        assert_eq!(step(800, p, false, false), None);
        assert_eq!(step(1400, p, true, false), None);
        assert_eq!(step(1999, p, false, false), None);
        assert_eq!(step(2000, p, false, false), Some((0, Corner::Clock)));
        assert_eq!(step(3000, p, false, false), None);
        assert_eq!(step(3400, (-9, -8), false, false), None);
        assert_eq!(step(3500, p, false, false), None);
        assert_eq!(step(4100, p, false, false), Some((0, Corner::Clock)));
    }

    #[test]
    fn seams_and_diagonal_neighbors_are_excluded() {
        let m = monitor(1, rect(0, 0, 1920, 1080), 96);
        for neighbor in [
            rect(-1024, 0, 0, 768),
            rect(0, -800, 1100, 0),
            rect(-800, -600, 0, 0),
        ] {
            let n = monitor(2, neighbor, 144);
            let mut state = Dwell::default();
            let start = Instant::now();
            for time in [start, start + Duration::from_secs(1)] {
                assert_eq!(
                    state.update(time, (0, 0), false, [(&m, false), (&n, false)].into_iter()),
                    None
                );
            }
            assert!(state.current.is_none());
            assert_eq!(
                state.update(
                    start,
                    (1919, 0),
                    false,
                    [(&m, false), (&n, false)].into_iter()
                ),
                None
            );
            assert_eq!(
                state.update(
                    start + Duration::from_secs(1),
                    (1919, 0),
                    false,
                    [(&m, false), (&n, false)].into_iter()
                ),
                Some((0, Corner::Controls))
            );
        }
    }

    #[test]
    fn snap_uses_negative_work_area_odd_sizes_and_invisible_frame() {
        let work = rect(-1921, 40, 0, 1041);
        let frame = rect(-1000, 45, -500, 545);
        assert_eq!(
            snap_target(work, (-1500, 42), frame, frame),
            Some(rect(-1921, 40, -961, 540))
        );
        assert_eq!(
            snap_target(work, (-900, 1030), frame, frame),
            Some(rect(-961, 540, 0, 1041))
        );
        let raw = rect(-1008, 45, -492, 553);
        assert_eq!(
            snap_target(work, (-100, 520), raw, frame),
            Some(rect(-969, 40, 8, 1049))
        );
        assert_eq!(snap_target(Rect::default(), (0, 0), raw, frame), None);
    }

    #[test]
    fn snap_rejects_resize_cancel_reused_handle_and_missing_shift() {
        let a = Drag {
            id: (8, 9, 10),
            raw: rect(0, 0, 800, 600),
            dpi: 96,
        };
        let b = Drag {
            raw: rect(-900, -100, -100, 500),
            ..a
        };
        assert!(a.moved(b, true, false));
        assert!(!a.moved(a, true, false));
        assert!(!a.moved(b, false, false));
        assert!(!a.moved(b, true, true));
        assert!(!a.moved(
            Drag {
                id: (8, 9, 11),
                ..b
            },
            true,
            false
        ));
        assert!(!a.moved(
            Drag {
                raw: rect(-800, -100, -100, 500),
                ..b
            },
            true,
            false
        ));
        assert!(a.moved(
            Drag {
                raw: rect(-1500, -100, -300, 800),
                dpi: 144,
                ..b
            },
            true,
            false
        ));
    }
}
