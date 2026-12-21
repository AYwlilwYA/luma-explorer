use luma_ui::tray_drag::SystemIcon;
use shell_protocol::{TrayClickKind, TrayItemWire as Item};
use platform_win32::printers::Printer;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

const BASE: u64 = 0x4c55_4d41_5052_4e54;
const EXES: [&str; 4] = [
    "luma-print-queue",
    "luma-battery",
    "luma-ras-vpn",
    "luma-update-restart",
];
const HIDDEN: [&str; 4] = [
    "__luma_printer_folded__",
    "__luma_battery_folded__",
    "__luma_vpn_folded__",
    "__luma_update_folded__",
];

fn index(item: &Item) -> Option<usize> {
    let idx = usize::try_from(item.id.checked_sub(BASE)?).ok()?;
    (*EXES.get(idx)? == item.exe_path && item.pid == 0 && item.owner_hwnd == 0).then_some(idx)
}
pub fn hidden(item: &Item) -> Option<&'static str> {
    index(item).map(|i| HIDDEN[i])
}
pub fn icon(item: &Item) -> Option<SystemIcon> {
    match index(item)? {
        0 => Some(SystemIcon::Printer {
            problem: item.automation_id == "sys:print-error",
        }),
        1 => {
            let (kind, raw) = item.automation_id.rsplit_once(':')?;
            let percent = raw.parse::<u8>().ok().filter(|p| *p <= 100)?;
            Some(SystemIcon::Battery {
                percent,
                charging: kind == "sys:charging",
            })
        }
        2 => Some(SystemIcon::Vpn),
        _ => Some(SystemIcon::Update),
    }
}

pub fn route(item: &Item) -> Option<(usize, &'static str)> {
    use shell_protocol::settings_page as page;
    Some(match icon(item)? {
        SystemIcon::Printer { .. } => (page::PRINTERS, "ms-settings:printers"),
        SystemIcon::Battery { .. } => (page::PLAN, "ms-settings:batterysaver"),
        SystemIcon::Vpn => (page::NETWORK, "ms-settings:network-vpn"),
        SystemIcon::Update => (page::UPDATE, "ms-settings:windowsupdate"),
    })
}

fn native(item: &Item, kind: usize) -> bool {
    if item.id == BASE + kind as u64 {
        return true;
    }
    let exe = item
        .exe_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let title = item.tooltip.to_ascii_lowercase();
    let windows = matches!(
        exe.as_str(),
        "explorer.exe" | "shellexperiencehost.exe" | "rundll32.exe" | ""
    );
    let has = |keys: &[&str]| keys.iter().any(|s| title.contains(s));
    match kind {
        0 => {
            matches!(
                exe.as_str(),
                "spoolsv.exe" | "spooler.exe" | "printqueue.exe" | "printisolationhost.exe"
            ) || ((windows || matches!(exe.as_str(), "printui.exe" | "splwow64.exe"))
                && has(&[
                    "打印",
                    "print queue",
                    "printer",
                    "printing",
                    "document pending",
                    "documents pending",
                ]))
        }
        1 => windows && has(&["battery", "电池", "正在充电", "% available", "% remaining"]),
        2 => (windows || exe == "rasphone.exe") && has(&["vpn", "虚拟专用网络"]),
        _ => {
            exe == "musnotifyicon.exe"
                || (windows
                    && has(&[
                        "windows update",
                        "windows 更新",
                        "restart required",
                        "需要重启",
                    ]))
        }
    }
}

fn entry(kind: usize, tag: String, tooltip: String) -> Item {
    Item {
        id: BASE + kind as u64,
        tooltip,
        exe_path: EXES[kind].into(),
        pid: 0,
        icon_hash: None,
        promoted: true,
        automation_id: tag,
        owner_hwnd: 0,
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Queue {
    active: Arc<[Printer]>,
    jobs: u32,
    problem: bool,
}

impl Queue {
    fn collect(rows: Vec<Printer>) -> Self {
        let active: Vec<_> = rows.into_iter().filter(|p| p.jobs > 0).collect();
        Self {
            jobs: active.iter().fold(0u32, |n, p| n.saturating_add(p.jobs)),
            problem: active.iter().any(|p| p.problem),
            active: active.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum PrintAction {
    Open(String),
    Preferences(String),
    Page(Arc<[Printer]>, usize),
    Settings,
}

pub fn is_print_queue(item: &Item) -> bool {
    index(item) == Some(0)
}

// 将菜单行绑定到快照内的完整设备名，避免轮询排序变化后打开其他队列。
pub fn print_rows(active: Arc<[Printer]>, page: usize) -> Vec<(String, PrintAction)> {
    const SIZE: usize = 7;
    let mut rows = Vec::new();
    let first = page.saturating_mul(SIZE);
    for (i, p) in active.iter().enumerate().skip(first).take(SIZE) {
        let label = if active.len() == 1 {
            format!("打开打印队列 · {} 个任务", p.jobs)
        } else {
            let name: String = p.name.chars().filter(|c| !c.is_control()).collect();
            format!("{}. {} · {}", i + 1, name, p.jobs)
        };
        rows.push((label, PrintAction::Open(p.name.clone())));
    }
    if let [p] = active.as_ref() {
        rows.push(("打印首选项".into(), PrintAction::Preferences(p.name.clone())));
    }
    if page > 0 {
        rows.push(("上一页".into(), PrintAction::Page(active.clone(), page - 1)));
    }
    if first.saturating_add(SIZE) < active.len() {
        rows.push(("下一页".into(), PrintAction::Page(active, page + 1)));
    }
    rows.push(("\x1f打印机和扫描仪".into(), PrintAction::Settings));
    rows
}

fn valid_printer(name: &str) -> bool {
    !name.trim().is_empty() && !name.trim_start().starts_with(['/', '-'])
        && !name.contains(['"', '/']) && !name.chars().any(char::is_control)
}

// 通过固定系统组件打开指定打印机窗口，不读取作业标题或执行队列写操作。
pub fn launch_printer(name: &str, preferences: bool) -> bool {
    if !valid_printer(name) { return false; }
    let mut dir = [0; 1024];
    let len = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut dir)) } as usize;
    if !(1..dir.len()).contains(&len) { return false; }
    let dir = std::path::PathBuf::from(String::from_utf16_lossy(&dir[..len]));
    let flag = if preferences { "/e" } else { "/o" };
    let launched = std::process::Command::new(dir.join("rundll32.exe"))
        .current_dir(&dir)
        .args(["printui.dll,PrintUIEntry", flag, "/n", name])
        .spawn()
        .is_ok();
    platform_win32::log_input_event("tray_printer", if launched { "window_requested" } else { "launch_failed" });
    launched
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Status {
    battery: Option<(u8, bool)>,
    vpn: bool,
    update: bool,
}

fn battery(flags: u8, percent: u8) -> Option<(u8, bool)> {
    (flags & 128 == 0 && percent <= 100).then_some((percent, flags & 8 != 0))
}

fn connected_vpn() -> bool {
    use windows::Win32::NetworkManagement::Rras::*;
    let sample = RASCONNW {
        dwSize: size_of::<RASCONNW>() as u32,
        ..Default::default()
    };
    let mut rows = vec![sample; 4];
    for _ in 0..3 {
        let mut bytes = size_of_val(rows.as_slice()) as u32;
        let mut count = 0;
        match unsafe { RasEnumConnectionsW(Some(rows.as_mut_ptr()), &mut bytes, &mut count) } {
            ERROR_BUFFER_TOO_SMALL => {
                let n = (bytes as usize).div_ceil(size_of::<RASCONNW>());
                if n > 256 || n <= rows.len() {
                    return false;
                }
                rows.resize(n, sample);
            }
            0 => {
                return rows.iter().take(count as usize).any(|row| {
                    let ty = &row.szDeviceType;
                    let end = ty.iter().position(|c| *c == 0).unwrap_or(ty.len());
                    if !String::from_utf16_lossy(&ty[..end]).eq_ignore_ascii_case("vpn") {
                        return false;
                    }
                    let mut status = RASCONNSTATUSW {
                        dwSize: size_of::<RASCONNSTATUSW>() as u32,
                        ..Default::default()
                    };
                    let rc = unsafe { RasGetConnectStatusW(row.hrasconn, &mut status) };
                    rc == 0 && status.dwError == 0 && status.rasconnstate == RASCS_Connected
                });
            }
            _ => return false,
        }
    }
    false
}

fn probe() -> Option<Status> {
    use windows::Win32::System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        Registry::*,
    };
    use windows::core::w;
    let mut s = SYSTEM_POWER_STATUS::default();
    let battery = unsafe { GetSystemPowerStatus(&mut s) }
        .ok()
        .and_then(|_| battery(s.BatteryFlag, s.BatteryLifePercent));
    let mut key = HKEY::default();
    let path = w!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired"
    );
    let update =
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, Some(0), KEY_QUERY_VALUE, &mut key) }
            .is_ok();
    if update {
        let _ = unsafe { RegCloseKey(key) };
    }
    Some(Status {
        battery,
        vpn: connected_vpn(),
        update,
    })
}

fn queue() -> Option<Queue> {
    platform_win32::printers::list().ok().map(Queue::collect)
}

#[derive(Default)]
struct Poll<T> {
    rx: Option<Receiver<Option<T>>>,
    next: Option<Instant>,
    started: Option<Instant>,
    last_success: Option<Instant>,
    state: T,
}

impl<T: Default + Send + Clone + Eq + 'static> Poll<T> {
    fn tick(
        &mut self,
        enabled: bool,
        seconds: u64,
        label: &'static str,
        read: fn() -> Option<T>,
    ) -> bool {
        let now = Instant::now();
        let before = self.state.clone();
        let ttl = Duration::from_secs(seconds * 3);
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Some(s)) => {
                    if self.started.is_some_and(|t| now.duration_since(t) < ttl) {
                        self.state = s;
                        self.last_success = self.started;
                    }
                    self.rx = None;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    platform_win32::log_input_event(label, "unavailable");
                    self.next = Some(now + Duration::from_secs(30));
                    self.rx = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self
            .last_success
            .is_some_and(|t| now.duration_since(t) > ttl)
        {
            self.state = T::default();
        }
        if enabled && self.rx.is_none() && self.next.is_none_or(|t| now >= t) {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.next = Some(now + Duration::from_secs(seconds));
            self.started = Some(now);
            if std::thread::Builder::new()
                .name(label.into())
                .spawn(move || {
                    let _ = tx.send(read());
                })
                .is_ok()
            {
                self.rx = Some(rx);
            }
        }
        if self.state != before {
            platform_win32::log_input_event(label, "changed");
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
pub struct SystemPoll {
    queue: Poll<Queue>,
    last_queue_click: Option<Instant>,
    status: Poll<Status>,
}
impl SystemPoll {
    pub fn print_action(&mut self, kind: TrayClickKind, now: Instant, double_time: Duration) -> Option<PrintAction> {
        let active = &self.queue.state.active;
        if kind == TrayClickKind::RightClick {
            self.last_queue_click = None;
            return Some(PrintAction::Page(active.clone(), 0));
        }
        if kind == TrayClickKind::MiddleClick || active.is_empty() { return None; }
        if self.last_queue_click.is_some_and(|t| now.saturating_duration_since(t) <= double_time) {
            return None;
        }
        self.last_queue_click = Some(now);
        match active.as_ref() {
            [p] => Some(PrintAction::Open(p.name.clone())),
            _ => Some(PrintAction::Page(active.clone(), 0)),
        }
    }

    pub fn tick(&mut self, enabled: bool) -> bool {
        let printer = self.queue.tick(enabled, 3, "tray_printer", queue);
        self.status.tick(enabled, 8, "tray_system", probe) || printer
    }

    pub fn items(&self, items: &[Item]) -> Vec<Item> {
        let mut out = Vec::new();
        let q = &self.queue.state;
        let s = self.status.state;
        if q.jobs > 0 && !items.iter().any(|it| native(it, 0)) {
            out.push(entry(
                0,
                if q.problem {
                    "sys:print-error"
                } else {
                    "sys:print"
                }
                .into(),
                format!(
                    "{} · {} 个任务{}",
                    match q.active.as_ref() {
                        [p] => p.name.clone(),
                        many => format!("{} 台打印机", many.len()),
                    },
                    q.jobs,
                    if q.problem { " · 需要处理" } else { "" }
                ),
            ));
        }
        if let Some((pct, charging)) = s.battery
            && !items.iter().any(|it| native(it, 1))
        {
            let (label, id) = if charging {
                ("充电中", "charging")
            } else {
                ("电池", "battery")
            };
            out.push(entry(
                1,
                format!("sys:{id}:{pct}"),
                format!("{label} · {pct}%"),
            ));
        }
        if s.vpn && !items.iter().any(|it| native(it, 2)) {
            out.push(entry(2, "sys:vpn".into(), "VPN 已连接".into()));
        }
        if s.update && !items.iter().any(|it| native(it, 3)) {
            out.push(entry(3, "sys:update".into(), "Windows 更新需要重启".into()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(name: &str, jobs: u32, problem: bool) -> Printer {
        Printer { name: name.into(), jobs, problem, default: false }
    }

    #[test]
    fn printer_only_reports_active_queues_and_opens_once() {
        let mut poll = SystemPoll::default();
        let idle = device("Offline", 0, true);
        poll.queue.state = Queue::collect(vec![idle.clone()]);
        assert!(poll.items(&[]).is_empty());
        poll.queue.state = Queue::collect(vec![idle, device("PDF", 1, false)]);
        let items = poll.items(&[]);
        assert_eq!(icon(&items[0]), Some(SystemIcon::Printer { problem: false }));
        assert!(items[0].tooltip.contains("PDF"));
        let now = Instant::now();
        let span = Duration::from_millis(500);
        assert!(matches!(poll.print_action(TrayClickKind::LeftClick, now, span), Some(PrintAction::Open(n)) if n == "PDF"));
        assert!(poll.print_action(TrayClickKind::DoubleClick, now, span).is_none());
        assert!(poll.print_action(TrayClickKind::LeftClick, now, span).is_none());
        assert!(matches!(poll.print_action(TrayClickKind::RightClick, now, span), Some(PrintAction::Page(_, 0))));
        assert!(valid_printer(r"\\server\Printer A"));
        assert!(!valid_printer("/x"));
        assert!(!valid_printer("test\"\r\n"));
    }

    #[test]
    fn printer_menu_keeps_snapshot_across_poll_and_pages() {
        let mut poll = SystemPoll::default();
        poll.queue.state = Queue::collect((1..=9).map(|i| device(&format!("Q{i}"), 1, false)).collect());
        let Some(PrintAction::Page(active, page)) = poll.print_action(
            TrayClickKind::LeftClick, Instant::now(), Duration::ZERO,
        ) else { panic!("缺少队列菜单") };
        poll.queue.state = Queue::collect(vec![device("New", 2, false)]);
        let rows = print_rows(active, page);
        assert!(matches!(&rows[0].1, PrintAction::Open(n) if n == "Q1"));
        let PrintAction::Page(active, page) = rows[7].1.clone() else { panic!("缺少下一页") };
        let next = print_rows(active, page);
        assert!(matches!(&next[0].1, PrintAction::Open(n) if n == "Q8"));
        assert!(matches!(next[2].1, PrintAction::Page(_, 0)));
    }

    #[test]
    fn tray_system_unknown_battery_and_charging() {
        assert_eq!(battery(255, 0), None);
        assert_eq!(battery(128, 0), None);
        assert_eq!(battery(8, 255), None);
        assert_eq!(battery(1, 100), Some((100, false)));
        assert_eq!(battery(9, 53), Some((53, true)));
    }

    #[test]
    fn tray_system_conditional_routes_and_native_duplicates() {
        use shell_protocol::settings_page as page;
        let mut poll = SystemPoll::default();
        assert!(poll.items(&[]).is_empty());
        poll.queue.state = Queue::collect(vec![device("A", 2, true)]);
        poll.status.state = Status {
            battery: Some((75, true)),
            vpn: true,
            update: true,
        };
        let items = poll.items(&[]);
        assert_eq!(
            items
                .iter()
                .map(|it| route(it).unwrap().0)
                .collect::<Vec<_>>(),
            [page::PRINTERS, page::PLAN, page::NETWORK, page::UPDATE]
        );
        assert_eq!(
            icon(&items[1]),
            Some(SystemIcon::Battery {
                percent: 75,
                charging: true
            })
        );
        let mut native = items[0].clone();
        native.id = 123;
        native.exe_path = "explorer.exe".into();
        native.tooltip = "正在打印".into();
        assert_eq!(poll.items(&[native]).len(), 3);
        assert_eq!(icon(&items[0]), Some(SystemIcon::Printer { problem: true }));
        let saved = crate::tray_model::placement(&[], &items, &[], &items[0], None);
        assert_eq!(crate::tray_model::split(&[], items, &saved).0.len(), 3);
    }
}
