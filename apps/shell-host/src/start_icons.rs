//! 开始菜单可见结果优先，通用图标读取与界面更新分开。
use platform_win32::ExtractedIcon;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const READY: u32 = WM_APP + 36;
type ResultItem = (String, Option<ExtractedIcon>);

pub fn search_key(action: &shell_core::StartMenuAction) -> Option<&str> {
    use shell_core::{StartMenuAction as Action, SystemActionKind as System};
    match action {
        Action::LaunchApp(path) => Some(path),
        Action::System(System::TaskManager) => Some("taskmgr"),
        Action::System(System::Settings) => Some("ms-settings:"),
        Action::System(System::Terminal) => Some("luma-terminal"),
        _ => None,
    }
}

#[derive(Default)]
struct Queue {
    pending: [VecDeque<String>; 2],
    running: [bool; 2],
    active: HashSet<String>,
    failed: HashMap<String, Instant>,
    ready: Vec<ResultItem>,
    notified: bool,
}

impl Queue {
    fn submit(&mut self, path: String, priority: bool, now: Instant) {
        if path.is_empty() || path == "taskmgr"
            || self.failed.get(&path).is_some_and(|&retry| now < retry)
        { return; }
        let lane = usize::from(priority);
        if self.active.insert(path.clone()) {
            self.pending[lane].push_back(path);
        } else if priority && let Some(at) = self.pending[0].iter().position(|p| p == &path) {
            self.pending[0].remove(at);
            self.pending[1].push_back(path);
        }
    }

    fn finish(&mut self, path: String, success: bool, now: Instant) {
        self.active.remove(&path);
        if success {
            self.failed.remove(&path);
        } else {
            self.failed.insert(path, now + Duration::from_secs(3));
        }
    }
}

#[derive(Default)]
pub struct Loader(Arc<Mutex<Queue>>);

impl Loader {
    pub fn request(&self, paths: Vec<String>, priority: bool, hwnd: HWND) {
        if paths.is_empty() { return; }
        let lane = usize::from(priority);
        {
            let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            for path in paths { queue.submit(path, priority, now); }
            if queue.running[lane] || queue.pending[lane].is_empty() { return; }
            queue.running[lane] = true;
        }
        let state = Arc::clone(&self.0);
        let window = hwnd.0 as usize;
        let result = std::thread::Builder::new().name(format!("start-icons-{lane}")).spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let mut count = 0;
            loop {
                let path = {
                    let mut queue = state.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(path) = queue.pending[lane].pop_front() else {
                        queue.running[lane] = false;
                        break;
                    };
                    path
                };
                let sibling = match path.as_str() {
                    "ms-settings:" => Some("luma-settings.exe"),
                    "luma-terminal" => Some("luma-terminal.exe"),
                    _ => None,
                }.and_then(|name| std::env::current_exe().ok().map(|p| p.with_file_name(name)));
                let source = sibling.as_ref().and_then(|p| p.to_str()).unwrap_or(&path);
                let icon = platform_win32::apps_index::start_menu_icon(source);
                count += 1;
                if priority {
                    tracing::debug!(target: "luma::start", packaged=platform_win32::apps_index::packaged_id(&path).is_some(),
                        available=icon.is_some(), "搜索图标读取完成");
                }
                let notify = {
                    let mut queue = state.lock().unwrap_or_else(|e| e.into_inner());
                    queue.ready.push((path, icon));
                    let due = priority || count == 1 || count % 8 == 0 || queue.pending[lane].is_empty();
                    if due && !queue.notified { queue.notified = true; true } else { false }
                };
                if notify && unsafe {
                    PostMessageW(Some(HWND(window as *mut _)), READY, WPARAM(0), LPARAM(0))
                }.is_err() {
                    state.lock().unwrap_or_else(|e| e.into_inner()).notified = false;
                }
            }
            if com { unsafe { CoUninitialize(); } }
        });
        if result.is_err() {
            let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
            queue.running[lane] = false;
            while let Some(path) = queue.pending[lane].pop_front() {
                queue.finish(path, false, Instant::now());
            }
            tracing::warn!(target: "luma::start", "无法启动图标读取线程");
        }
    }

    pub fn drain(&self) -> Vec<ResultItem> {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.notified = false;
        std::mem::take(&mut queue.ready)
    }

    pub fn finish(&self, path: String, success: bool) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).finish(path, success, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_icons_calc_query_before_index_uses_the_original_launch_key() {
        let mut menu = shell_core::StartMenuState::new();
        menu.open(None);
        for c in "calc".chars() { menu.push_char(c); }
        let mut queue = Queue::default();
        let path = r"C:\ProgramData\Programs\Accessories\Calculator.lnk";
        menu.set_apps(vec![shell_core::AppEntry::new("Calculator", path)]);
        let rows = menu.visible_rows(9);
        let row = rows.iter().find(|(row, _)| row.title == "Calculator").unwrap().0;
        let key = search_key(&row.primary_action).unwrap();
        queue.submit(key.to_owned(), true, Instant::now());
        assert_eq!(queue.pending[1].pop_front().as_deref(), Some(path));
        assert_eq!(search_key(&row.primary_action), Some(path));
    }

    #[test]
    fn start_icons_search_promotes_only_pending_and_never_duplicates() {
        let mut queue = Queue::default();
        let now = Instant::now();
        let app = r"shell:AppsFolder\Example.Calculator_xyz123!App";
        for path in ["Other.lnk", app, "Last.lnk"] { queue.submit(path.into(), false, now); }
        queue.submit(app.into(), true, now);
        queue.submit(app.into(), true, now);
        assert_eq!(queue.pending[0].len(), 2);
        assert_eq!(queue.pending[1].pop_front().as_deref(), Some(app));
        queue.submit(app.into(), true, now);
        assert!(queue.pending[1].is_empty());
        queue.finish(app.into(), true, now);
        assert!(!queue.active.contains(app));
    }

    #[test]
    fn start_icons_missing_or_failed_upload_can_retry_after_backoff() {
        let mut queue = Queue::default();
        let now = Instant::now();
        queue.submit("Calculator.lnk".into(), true, now);
        let path = queue.pending[1].pop_front().unwrap();
        queue.finish(path.clone(), false, now);
        queue.submit(path.clone(), true, now);
        assert!(queue.pending[1].is_empty());
        queue.submit(path.clone(), true, now + Duration::from_secs(4));
        assert_eq!(queue.pending[1].pop_front(), Some(path));
    }
}
