#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Direct(String),
    Application(String),
    Unknown,
}

fn valid_uri(uri: &str) -> bool {
    if uri.len() > 4096 || uri.contains(['\\', '"']) || uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if let Some(address) = uri.strip_prefix("https://").or_else(|| uri.strip_prefix("http://")) {
        let host = address.split(['/', '?', '#']).next().unwrap_or_default();
        return !host.is_empty() && !host.contains('@');
    }
    if uri.get(..12).is_some_and(|scheme| scheme.eq_ignore_ascii_case("ms-settings:")) {
        let page = &uri[12..];
        return page.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    }
    uri.strip_prefix("mailto:").is_some_and(|mail| {
        !mail.is_empty() && !mail.to_ascii_lowercase().contains("%0d") && !mail.to_ascii_lowercase().contains("%0a")
    })
}

// 目标只取通知的启动地址与注册来源，不解析正文、标题和显示名。
pub fn target(source: &str, launch: Option<&str>) -> Target {
    if let Some(uri) = launch.filter(|s| valid_uri(s)) {
        return Target::Direct(uri.to_owned());
    }
    if let Some((package, app)) = source.split_once('!')
        && package.contains('_') && !app.is_empty() && source.len() <= 128
        && [package, app].iter().all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    {
        return Target::Direct(format!(r"shell:AppsFolder\{source}"));
    }
    let lower = source.trim().to_ascii_lowercase();
    match lower.as_str() {
        "windows.systemtoast.windowsupdate" | "windows.systemtoast.windowsupdate.notification" =>
            return Target::Direct("ms-settings:windowsupdate".into()),
        "windows.systemtoast.securityandmaintenance" | "windows.systemtoast.windowsdefender" =>
            return Target::Direct("ms-settings:windowsdefender".into()),
        _ => {}
    }
    // 桌面应用的来源可能是路径或 AUMID（如 Tencent.QQ!App），只按已知键名映射。
    let leaf = lower.rsplit(['\\', '/']).next().unwrap_or_default();
    let base = leaf.split('!').next().unwrap_or(leaf);
    let stem = base.strip_suffix(".exe").unwrap_or(base);
    let key = match stem {
        "tencent.wechat" | "tencent.weixin" | "weixin" | "wechat" => "wechat",
        "tencent.qq" | "tencent.qqnt" | "tencent.qq_nt" | "qqnt" | "qq" | "com.tencent.qq" | "com.tencent.qqnt" => "qq",
        "microsoft.vscode" | "microsoft.visualstudiocode" | "vscode" | "code" => "code",
        "microsoft.microsoftedge" | "microsoft.edge" | "msedge" => "msedge",
        "google.chrome" | "chrome" => "chrome",
        "microsoft.office.outlook" | "outlook" => "outlook",
        "com.squirrel.discord.discord" | "discord" => "discord",
        "telegramdesktop" | "telegram" => "telegram",
        s if lower.ends_with(".exe") && !s.is_empty() => s,
        _ => return Target::Unknown,
    };
    Target::Application(key.to_owned())
}

pub fn matches_process(key: &str, exe: &str) -> bool {
    let leaf = exe.trim().rsplit(['\\', '/']).next().unwrap_or(exe);
    let lower = leaf.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    key.eq_ignore_ascii_case(stem)
        || (key == "wechat" && matches!(stem, "weixin" | "wechat"))
        || (key == "qq" && matches!(stem, "qq" | "qqnt" | "qq_nt" | "qqntfwk"))
}

// 多窗口进程优先取前台、活动、未最小化的可见窗口。
pub fn candidate_rank(active: bool, foreground: bool, minimized: bool) -> u8 {
    let mut score = 0u8;
    if foreground { score += 8; }
    if active { score += 4; }
    if !minimized { score += 2; }
    score
}

pub fn matches_installed(key: &str, name: &str) -> bool {
    let names: &[&str] = match key {
        "wechat" => &["微信", "WeChat", "Weixin"],
        "qq" => &["QQ", "腾讯QQ", "QQNT", "腾讯QQNT"],
        "code" => &["Visual Studio Code", "VS Code"],
        "msedge" => &["Microsoft Edge"],
        "chrome" => &["Google Chrome"],
        "outlook" => &["Microsoft Outlook", "Outlook"],
        "discord" => &["Discord"],
        "telegram" => &["Telegram Desktop"],
        _ => &[],
    };
    names.iter().any(|n| name.eq_ignore_ascii_case(n))
}

#[cfg(windows)]
fn focus_target_ok(hwnd: windows::Win32::Foundation::HWND, pid: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible};
    unsafe {
        let mut live = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut live)) != 0 && live == pid && IsWindowVisible(hwnd).as_bool()
    }
}

#[cfg(windows)]
pub fn focus(raw: isize, pid: u32) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::*;
    if raw == 0 || pid == 0 || pid == std::process::id() {
        return false;
    }
    let hwnd = HWND(raw as *mut _);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(700);
    loop {
        if !focus_target_ok(hwnd, pid) {
            return false;
        }
        unsafe {
            if GetForegroundWindow() == hwnd {
                return true;
            }
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            } else if !SetForegroundWindow(hwnd).as_bool() || GetForegroundWindow() != hwnd {
                let fg = GetForegroundWindow();
                let fg_tid = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
                let cur_tid = GetCurrentThreadId();
                let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
            }
        }
        if unsafe { GetForegroundWindow() } == hwnd {
            return focus_target_ok(hwnd, pid);
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

#[cfg(windows)]
pub struct Pending {
    pub id: (u64, u64),
    pub banner: bool,
    result: std::sync::mpsc::Receiver<Result<(), &'static str>>,
    deadline: std::time::Instant,
    _live: std::sync::Arc<()>,
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenOutcome {
    Opened,
    Failed(&'static str),
    TimedOut,
}

#[cfg(windows)]
impl OpenOutcome {
    pub fn opened(self) -> bool {
        matches!(self, OpenOutcome::Opened)
    }

    pub fn reason(self) -> &'static str {
        match self {
            OpenOutcome::Opened => "ok",
            OpenOutcome::Failed(reason) => reason,
            OpenOutcome::TimedOut => "timeout",
        }
    }
}

#[cfg(windows)]
impl Pending {
    fn timeout() -> std::time::Duration {
        let ms = std::env::var("LUMA_TEST_NOTIF_OPEN_TIMEOUT_MS").ok().and_then(|v| v.parse::<u64>().ok());
        ms.map_or(std::time::Duration::from_secs(10), |ms| std::time::Duration::from_millis(ms.clamp(50, 60_000)))
    }

    fn spawn(id: (u64, u64), banner: bool, work: impl FnOnce(std::time::Instant, std::sync::Weak<()>) -> Result<(), &'static str> + Send + 'static) -> Option<Self> {
        let deadline = std::time::Instant::now() + Self::timeout();
        let live = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&live);
        let (tx, result) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("luma-notif-open".into()).spawn(move || {
            if let Ok(ms) = std::env::var("LUMA_TEST_NOTIF_OPEN_DELAY_MS") {
                if let Ok(ms) = ms.parse::<u64>() {
                    std::thread::sleep(std::time::Duration::from_millis(ms.min(30_000)));
                }
            }
            if weak.strong_count() != 0 && std::time::Instant::now() < deadline {
                let _ = tx.send(work(deadline, weak));
            }
        }).ok()?;
        Some(Self { id, banner, result, deadline, _live: live })
    }

    pub fn luma_settings(id: (u64, u64), banner: bool) -> Option<Self> {
        Self::settings_page(id, banner, shell_protocol::settings_page::HOME)
    }

    fn settings_page(id: (u64, u64), banner: bool, page: usize) -> Option<Self> {
        use windows::{core::{HSTRING, PCWSTR, w}, Win32::{
            Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::*,
        }};
        let intent = crate::launch_placement::NotificationIntent::capture();
        Self::spawn(id, banner, move |deadline, live| {
            let query = unsafe { RegisterWindowMessageW(&HSTRING::from(shell_protocol::settings_page::PAGE_QUERY)) };
            if query == 0 { return Err("settings_query"); }
            let current = || live.strong_count() != 0 && std::time::Instant::now() < deadline;
            if !current() || !intent.unchanged() { return Err("superseded"); }
            crate::launch_placement::spawn_settings(page).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound { "settings_missing" } else { "settings_launch_failed" }
            })?;
            // 单实例转发会让新进程立即退出，向实际前台窗口核对目标页。
            while current() {
                unsafe {
                    if let Ok(hwnd) = FindWindowW(w!("LumaSettingsWindowClassV2"), PCWSTR::null())
                        && GetForegroundWindow() == hwnd && IsWindowVisible(hwnd).as_bool()
                        && !IsIconic(hwnd).as_bool()
                    {
                        let mut active = 0;
                        if SendMessageTimeoutW(hwnd, query, WPARAM(page), LPARAM(0),
                            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT, 100, Some(&mut active)).0 != 0
                            && active == 1 && GetForegroundWindow() == hwnd && current()
                        {
                            return Ok(());
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err("settings_not_visible")
        })
    }

    pub fn launch(id: (u64, u64), banner: bool, target: String) -> Option<Self> {
        if let Some(page) = crate::settings_routes::uri(&target)
        {
            return Self::settings_page(id, banner, page);
        }
        if platform_win32::apps_index::packaged_id(&target).is_some() {
            let intent = crate::launch_placement::NotificationIntent::capture();
            return Self::spawn(id, banner, move |deadline, live| {
                crate::launch_placement::notification_package(&target, intent, deadline, live)
            });
        }
        if target.starts_with(r"shell:AppsFolder\") {
            return None;
        }
        Self::spawn(id, banner, move |_, _| unsafe {
            use windows::{Win32::{System::Com::*, UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL}}, core::{HSTRING, w}};
            let co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let opened = if co.is_err() {
                false
            } else {
                let file = HSTRING::from(target);
                let mut request = SHELLEXECUTEINFOW {
                    cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
                    lpVerb: w!("open"),
                    lpFile: windows::core::PCWSTR(file.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                ShellExecuteExW(&mut request).is_ok()
            };
            if co.is_ok() { CoUninitialize(); }
            if opened { Ok(()) } else { Err("launch_failed") }
        })
    }

    pub fn focus_window(id: (u64, u64), banner: bool, hwnd_raw: isize, pid: u32) -> Option<Self> {
        Self::spawn(id, banner, move |_, _| if focus(hwnd_raw, pid) { Ok(()) } else { Err("focus_failed") })
    }

    pub fn poll(&self) -> Option<OpenOutcome> {
        match self.result.try_recv() {
            Ok(Ok(())) => Some(OpenOutcome::Opened),
            Ok(Err(reason)) => Some(OpenOutcome::Failed(reason)),
            Err(std::sync::mpsc::TryRecvError::Empty) if std::time::Instant::now() < self.deadline => None,
            Err(_) => Some(OpenOutcome::TimedOut),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_links_preserve_validated_targets() {
        assert_eq!(target("System", Some("MS-SETTINGS:printers")), Target::Direct("MS-SETTINGS:printers".into()));
        for path in ["MS-SETTINGS:printers?device=1", "ms-settings:about#x", "ms-settings:about/other"] {
            assert_eq!(target("System", Some(path)), Target::Unknown);
        }
    }

    #[cfg(windows)]
    fn confirm_settings_page(path: String) {
        let job = Pending::launch((7, 1), true, path.clone()).unwrap();
        loop {
            if let Some(result) = job.poll() {
                assert_eq!(result, OpenOutcome::Opened, "{path}");
                eprintln!("confirmed {path}");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "固定客机验证已保存网络、打印机与系统信息的冷启动及切页"]
    fn guest_local_settings_pages() {
        assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
        for uri in ["ms-settings:about", "MS-SETTINGS:printers", "ms-settings:network-wifisettings",
                    "ms-settings:connecteddevices", "ms-settings:personalization", "ms-settings:about"] {
            let Target::Direct(path) = target("System", Some(uri)) else { panic!() };
            confirm_settings_page(path);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "固定客机验证更新通知冷启动与复用切页"]
    fn guest_update_notification_pages() {
        assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
        for uri in [None, Some("ms-settings:windowsupdate-history"), Some("ms-settings:windowsupdate")] {
            let Target::Direct(path) = target("Windows.SystemToast.WindowsUpdate", uri) else { panic!() };
            confirm_settings_page(path);
        }
    }

    #[cfg(windows)]
    #[test]
    fn replaced_card_cancels_waiting_package_without_dispatch() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let (ready, waiting) = channel();
        let (resume, gate) = channel();
        let (result, received) = channel();
        let pending = Pending::spawn((9, 1), true, move |deadline, live| {
            ready.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(3)).unwrap();
            let outcome = crate::launch_placement::notification_package(
                r"shell:AppsFolder\Luma.NotPresent_123456789abcd!App", crate::launch_placement::NotificationIntent::capture(), deadline, live,
            );
            result.send(outcome).unwrap();
            outcome
        }).unwrap();
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(pending);
        resume.send(()).unwrap();
        assert_eq!(received.recv_timeout(Duration::from_secs(3)).unwrap(), Err("host_unavailable"));
    }

    #[cfg(windows)]
    #[test]
    fn expired_notification_and_invalid_package_cannot_launch() {
        let live = std::sync::Arc::new(());
        let result = crate::launch_placement::notification_package(
            "", crate::launch_placement::NotificationIntent::capture(), std::time::Instant::now(), std::sync::Arc::downgrade(&live),
        );
        assert_eq!(result, Err("host_unavailable"));
        assert!(Pending::launch((1, 2), true, r"shell:AppsFolder\bad id".into()).is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "隔离客机激活 Windows 设置"]
    fn notification_guest_settings() {
        use std::time::{Duration, Instant};
        assert_eq!(std::env::var("LUMA_RESUME_LAB").as_deref(), Ok("activate50"));
        let source = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        let Target::Direct(path) = target(source, None) else { panic!("missing application") };
        let start = Instant::now();
        let job = Pending::launch((1, 2), true, path).unwrap();
        loop {
            if let Some(result) = job.poll() {
                println!("notification settings {result:?} elapsed={:?}", start.elapsed());
                assert_eq!(result, OpenOutcome::Opened);
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(12));
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    #[test]
    fn notification_prefers_safe_destination_and_never_launches_arbitrary_text() {
        let uri = "https://example.org/mail/5";
        assert_eq!(target("Google.Chrome", Some(uri)), Target::Direct(uri.into()));
        assert_eq!(target("Acme.Mail_123!App", None), Target::Direct(r"shell:AppsFolder\Acme.Mail_123!App".into()));
        for uri in ["file:///C:/demo", r"C:\demo.exe", "https://", "http://host/\n", "ms-settings:demo test", "custom:123"] {
            assert_eq!(target("", Some(uri)), Target::Unknown);
        }
        assert_eq!(target("Windows.SystemToast.WindowsUpdate", None), Target::Direct("ms-settings:windowsupdate".into()));
        assert_eq!(target("Tencent.WeChat", None), Target::Application("wechat".into()));
        assert_eq!(target("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", None),
            Target::Direct(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into()));
        assert_eq!(target("Acme.Utility_123!App /other", None), Target::Unknown);
        assert!(matches_process("wechat", "Weixin"));
        assert!(matches_process("wechat", "WeChat.exe"));
        assert!(!matches_process("code", "CodeHelper"));
        assert!(matches_installed("code", "Visual Studio Code"));
        assert!(!matches_installed("code", "Uninstall Visual Studio Code"));
        assert_eq!(target("WeChat alert", None), Target::Unknown);
    }

    #[test]
    fn qq_and_qqnt_sources_are_recognized_without_loosening_uri_checks() {
        for source in [
            "Tencent.QQ", "Tencent.QQNT", "Tencent.QQNT.exe", "QQ", "QQNT", "qq",
            "com.tencent.qq", "com.tencent.qqnt", "Tencent.QQ!App",
            r"C:\Program Files\Tencent\QQNT\QQ.exe",
        ] {
            assert_eq!(target(source, None), Target::Application("qq".into()), "source={source}");
        }
        assert_eq!(target("Tencent.QQNT", Some("https://example.org/x")), Target::Direct("https://example.org/x".into()));
        assert_eq!(target("Tencent.QQNT", Some("file:///C:/demo")), Target::Application("qq".into()));
        assert_eq!(target("Tencent.QQNT", Some("javascript:alert(1)")), Target::Application("qq".into()));
        assert_eq!(target("QQ", None), Target::Application("qq".into()));
        assert_eq!(target("Luma.Test.App", None), Target::Unknown);
        for exe in ["QQ", "QQNT", "QQ.exe", "qqnt", r"C:\Program Files\Tencent\QQNT\QQ.exe"] {
            assert!(matches_process("qq", exe), "exe={exe}");
        }
        assert!(!matches_process("qq", "QQProtect"));
        assert!(!matches_process("qq", "QQBrowser"));
        assert!(matches_installed("qq", "QQ"));
        assert!(matches_installed("qq", "腾讯QQ"));
        assert!(matches_installed("qq", "QQNT"));
    }

    #[test]
    fn candidate_rank_prefers_foreground_then_active_then_restored() {
        assert!(candidate_rank(true, true, true) > candidate_rank(false, false, false));
        assert!(candidate_rank(false, true, true) > candidate_rank(true, false, false));
        assert!(candidate_rank(true, false, true) > candidate_rank(false, false, false));
        assert!(candidate_rank(false, false, false) > candidate_rank(false, false, true));
    }
}
