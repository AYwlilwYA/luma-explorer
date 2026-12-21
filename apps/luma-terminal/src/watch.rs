use std::time::{Duration, Instant};
use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::w,
};

#[derive(Default)]
struct Silence {
    since: Option<Instant>,
    prompted: bool,
    failures: u8,
}

impl Silence {
    fn prompt(&mut self, now: Instant, responsive: bool) -> bool {
        if responsive {
            *self = Self::default();
            return false;
        }
        self.failures = self.failures.saturating_add(1);
        let elapsed = now.duration_since(*self.since.get_or_insert(now));
        if self.prompted || self.failures < 4 || elapsed < Duration::from_secs(10) {
            return false;
        }
        self.prompted = true;
        true
    }
}

// 在独立线程检测本窗口的消息响应，只在用户确认后重建界面。
pub fn start(hwnd: HWND) {
    let handle = hwnd.0 as usize;
    let result = std::thread::Builder::new()
        .name("luma-window-watch".into())
        .spawn(move || unsafe {
            let window = HWND(handle as _);
            let mut state = Silence::default();
            loop {
                std::thread::sleep(Duration::from_secs(2));
                if !IsWindow(Some(window)).as_bool() {
                    break;
                }
                let responsive = SendMessageTimeoutW(
                    window, WM_NULL, WPARAM(0), LPARAM(0),
                    SMTO_BLOCK | SMTO_ABORTIFHUNG, 850, None,
                ).0 != 0;
                if state.prompt(Instant::now(), responsive) && IsWindow(Some(window)).as_bool() {
                    tracing::warn!("终端界面持续未响应，等待用户选择");
                    let rebuild = MessageBoxW(
                        None,
                        w!("终端界面持续未响应。是否重建界面？\n\n正在运行的命令会保留。分屏将还原为独立标签，未提交的界面输入可能丢失。\n选择“否”会继续等待。"),
                        w!("Luma 终端 · 恢复界面"),
                        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
                    );
                    if rebuild == IDYES && IsWindow(Some(window)).as_bool() {
                        crate::bridge::restart();
                    }
                }
            }
        });
    if let Err(error) = result {
        tracing::warn!(%error,"终端响应检测未启动");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stalls_require_repeated_failures_and_one_decision_per_episode() {
        let mut s = Silence::default();
        let t = Instant::now();
        for n in [0, 1, 2, 3, 4, 9] {
            assert!(!s.prompt(t + Duration::from_secs(n), false));
        }
        assert!(s.prompt(t + Duration::from_secs(10), false));
        assert!(!s.prompt(t + Duration::from_secs(90), false));
        assert!(!s.prompt(t + Duration::from_secs(91), true));
        assert!(!s.prompt(t + Duration::from_secs(92), false));
        assert!(!s.prompt(t + Duration::from_secs(150), false));
    }
}
