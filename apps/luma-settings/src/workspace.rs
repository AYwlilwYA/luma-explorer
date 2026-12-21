use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::*,
        },
        System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    Save,
    Preview,
    Restore,
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Bounds {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Bounds {
    fn from_rect(r: RECT) -> Option<Self> {
        let w = r.right.checked_sub(r.left)?;
        let h = r.bottom.checked_sub(r.top)?;
        (w > 0 && h > 0).then_some(Self {
            x: r.left,
            y: r.top,
            w,
            h,
        })
    }

    fn valid(self) -> bool {
        (1..=131072).contains(&self.w)
            && (1..=131072).contains(&self.h)
            && self.x.unsigned_abs() <= 131072
            && self.y.unsigned_abs() <= 131072
    }

    // 按工作区比例映射并保证窗口仍在屏幕内。
    fn map(self, old: Self, new: Self) -> Option<Self> {
        if !self.valid() || !old.valid() || !new.valid() {
            return None;
        }
        let axis = |origin: i32, size: i32, a: i32, b: i32, c: i32, d: i32| {
            let ratio = d as f64 / b as f64;
            let span = ((size as f64 * ratio).round() as i32).clamp(size.min(96).min(d), d);
            (
                c + (((origin - a) as f64 * ratio).round() as i32).clamp(0, d - span),
                span,
            )
        };
        let (x, w) = axis(self.x, self.w, old.x, old.w, new.x, new.w);
        let (y, h) = axis(self.y, self.h, old.y, old.h, new.y, new.h);
        Some(Self { x, y, w, h })
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq, Deserialize, Serialize)]
struct Identity {
    hwnd: isize,
    pid: u32,
    created: u64,
    tid: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Item {
    id: Identity,
    screen: String,
    area: Bounds,
    rect: Bounds,
}

fn identity(h: HWND) -> Option<Identity> {
    unsafe {
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(h, Some(&mut pid));
        if tid == 0 || pid == std::process::id() {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let result = GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(Identity {
            hwnd: h.0 as isize,
            pid,
            tid,
            created: ((start.dwHighDateTime as u64) << 32) | start.dwLowDateTime as u64,
        })
    }
}

fn display(m: HMONITOR) -> Option<(String, Bounds)> {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = std::mem::size_of_val(&i) as u32;
    if !unsafe { GetMonitorInfoW(m, &mut i.monitorInfo) }.as_bool() {
        return None;
    }
    let n = i
        .szDevice
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(i.szDevice.len());
    Some((
        String::from_utf16_lossy(&i.szDevice[..n]),
        Bounds::from_rect(i.monitorInfo.rcWork)?,
    ))
}

fn screens() -> HashMap<String, Bounds> {
    unsafe extern "system" fn visit(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        if let Some((name, b)) = display(m) {
            unsafe { &mut *(l.0 as *mut HashMap<String, Bounds>) }.insert(name, b);
        }
        BOOL(1)
    }
    let mut out = HashMap::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(std::ptr::from_mut(&mut out) as isize),
        );
    }
    out
}

// 仅捕获当前桌面普通可见窗口，排除工具窗、全屏和拥有者弹窗。
fn capture(h: HWND) -> Option<Item> {
    unsafe {
        if !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || IsZoomed(h).as_bool()
            || GetWindow(h, GW_OWNER).is_ok()
            || GetWindowTextLengthW(h) == 0
        {
            return None;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST).0 != 0
            || GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0
        {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, std::ptr::from_mut(&mut cloaked).cast(), 4).ok()?;
        if cloaked != 0 {
            return None;
        }
        let id = identity(h)?;
        let (screen, area) = display(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST))?;
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some(Item {
            id,
            screen,
            area,
            rect: Bounds::from_rect(r)?,
        })
    }
}

fn collect() -> Vec<Item> {
    unsafe extern "system" fn visit(h: HWND, l: LPARAM) -> BOOL {
        let rows = unsafe { &mut *(l.0 as *mut Vec<Item>) };
        if let Some(v) = capture(h) {
            rows.push(v)
        }
        BOOL(1)
    }
    let mut data = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut data) as isize));
    }
    data
}

fn store(name: &str, items: &[Item]) -> Result<(), String> {
    if items.is_empty() {
        return Err("没有可保存的普通窗口".into());
    }
    let value = serde_json::json!({"schema":1,"windows":items});
    crate::sys_backend::write_json_atomic(&crate::sys_backend::luma_config_dir().join(name), &value)
        .map_err(|e| format!("无法保存工作区 · {e}"))
}

fn load(name: &str) -> Result<Vec<Item>, String> {
    let mut v =
        crate::sys_backend::read_json_object(&crate::sys_backend::luma_config_dir().join(name));
    if v["schema"] != 1 {
        return Err("尚无可用的工作区快照".into());
    }
    serde_json::from_value(v["windows"].take()).map_err(|_| "快照格式无效，请重新保存".into())
}

pub(crate) fn run(cmd: Command) -> Result<String, String> {
    const SAVED: &str = "workspace.json";
    const UNDO: &str = "workspace-undo.json";
    let live = collect();
    if cmd == Command::Save {
        store(SAVED, &live)?;
        return Ok(format!("工作区已保存 · {} 个窗口", live.len()));
    }
    let old = load(if cmd == Command::Undo { UNDO } else { SAVED })?;
    let total = old.len();
    let mut lookup: HashMap<_, _> = live.into_iter().map(|x| (x.id, x)).collect();
    let screens = screens();
    let mut plan = Vec::new();
    let mut fallback = 0;
    for snap in old {
        let Some(current) = lookup.remove(&snap.id) else {
            continue;
        };
        let target = screens.get(&snap.screen).copied().unwrap_or_else(|| {
            fallback += 1;
            current.area
        });
        if let Some(rect) = snap.rect.map(snap.area, target) {
            plan.push((current, rect))
        }
    }
    if cmd == Command::Preview {
        return Ok(format!(
            "可恢复 {}/{} 个窗口 · {} 个需换屏",
            plan.len(),
            total,
            fallback
        ));
    }
    if plan.is_empty() {
        return Err("没有匹配的窗口，请重新打开并保存工作区".into());
    }
    if cmd == Command::Restore {
        store(
            UNDO,
            &plan
                .iter()
                .map(|(item, _)| item.clone())
                .collect::<Vec<_>>(),
        )?;
    }
    let mut applied = 0;
    for (item, b) in plan {
        let h = HWND(item.id.hwnd as *mut _);
        if capture(h).is_none_or(|x| x.id != item.id || x.rect != item.rect) {
            continue;
        }
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        if unsafe { SetWindowPos(h, None, b.x, b.y, b.w, b.h, flags) }.is_ok() {
            applied += 1
        }
    }
    Ok(format!(
        "已请求排布 {applied} 个窗口 · 跳过 {} 个",
        total - applied
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_negative_origin_and_dpi() {
        let left = Bounds {
            x: -1920,
            y: -100,
            w: 1920,
            h: 1080,
        };
        let right = Bounds {
            x: 0,
            y: 40,
            w: 1280,
            h: 720,
        };
        let sample = Bounds {
            x: -1440,
            y: 170,
            w: 960,
            h: 540,
        };
        assert_eq!(
            sample.map(left, right),
            Some(Bounds {
                x: 320,
                y: 220,
                w: 640,
                h: 360
            })
        );
        assert_eq!(sample.map(left, left), Some(sample));
    }
    #[test]
    fn workspace_rejects_invalid_and_clamps_overflow() {
        let area = Bounds {
            x: 0,
            y: 0,
            w: 900,
            h: 560,
        };
        assert_eq!(area.map(Bounds { w: 0, ..area }, area), None);
        assert_eq!(
            Bounds {
                x: i32::MIN,
                ..area
            }
            .map(area, area),
            None
        );
        assert_eq!(
            Bounds {
                x: -500,
                w: 1500,
                ..area
            }
            .map(area, area),
            Some(area)
        );
    }
}

#[cfg(test)]
#[test]
fn workspace_guest_round_trip() {
    let Ok(value) = std::env::var("LUMA_WORKSPACE_FIXTURE") else {
        return;
    };
    let pid = value.parse::<u32>().unwrap();
    let all = collect();
    let pair: Vec<_> = all.iter().filter(|x| x.id.pid == pid).cloned().collect();
    assert_eq!(pair.len(), 2);
    run(Command::Save).unwrap();
    let before = unsafe { GetForegroundWindow() };
    let wait = |items: &[Item]| {
        for _ in 0..100 {
            if items
                .iter()
                .all(|w| capture(HWND(w.id.hwnd as *mut _)).is_some_and(|t| t.rect == w.rect))
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("layout mismatch")
    };
    let mut moved = pair.clone();
    for w in &mut moved {
        w.rect.x += 35;
        w.rect.y += 25;
        let b = w.rect;
        unsafe {
            SetWindowPos(
                HWND(w.id.hwnd as *mut _),
                None,
                b.x,
                b.y,
                b.w,
                b.h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            )
        }
        .unwrap()
    }
    wait(&moved);
    let saved = load("workspace.json").unwrap();
    assert!(saved.len() >= 2);
    let mut selected = pair.clone();
    selected.push(Item {
        id: Identity {
            created: 0,
            ..pair[0].id
        },
        ..pair[0].clone()
    });
    store("workspace.json", &selected).unwrap();
    assert!(run(Command::Preview).unwrap().contains("2/3"));
    run(Command::Restore).unwrap();
    wait(&pair);
    run(Command::Undo).unwrap();
    wait(&moved);
    assert_eq!(unsafe { GetForegroundWindow() }, before);
    println!("workspace windows=2 stale=1 undo=ok foreground=unchanged");
}
