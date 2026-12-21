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
    if let Some(page) = uri.strip_prefix("ms-settings:") {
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
    let lower = source.to_ascii_lowercase();
    match lower.as_str() {
        "windows.systemtoast.windowsupdate" | "windows.systemtoast.windowsupdate.notification" =>
            return Target::Direct("ms-settings:windowsupdate".into()),
        "windows.systemtoast.securityandmaintenance" | "windows.systemtoast.windowsdefender" =>
            return Target::Direct("ms-settings:windowsdefender".into()),
        _ => {}
    }
    let stem = lower.rsplit(['\\','/']).next().unwrap_or_default();
    let stem = stem.strip_suffix(".exe").unwrap_or(stem);
    let key = match stem {
        "tencent.wechat" | "tencent.weixin" | "weixin" | "wechat" => "wechat",
        "tencent.qq" | "tencent.qqnt" | "qqnt" | "qq" => "qq",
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

pub fn matches_process(key:&str, exe:&str) -> bool {
    key.eq_ignore_ascii_case(exe) || (key == "wechat" && exe.eq_ignore_ascii_case("weixin"))
        || (key == "qq" && exe.eq_ignore_ascii_case("qqnt"))
}

pub fn matches_installed(key:&str, name:&str) -> bool {
    let names: &[&str] = match key {
        "wechat" => &["微信", "WeChat", "Weixin"],
        "qq" => &["QQ", "腾讯QQ"],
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
pub fn focus(raw: isize, pid: u32) -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let hwnd = HWND(raw as *mut _);
    unsafe {
        let mut live = 0;
        if raw == 0 || pid == 0 || pid == std::process::id()
            || GetWindowThreadProcessId(hwnd, Some(&mut live)) == 0 || live != pid
            || !IsWindowVisible(hwnd).as_bool()
        {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        GetForegroundWindow() == hwnd || SetForegroundWindow(hwnd).as_bool()
    }
}

#[cfg(windows)]
pub struct Pending {
    pub id: (u64, u64),
    pub banner: bool,
    result: std::sync::mpsc::Receiver<bool>,
    start: std::time::Instant,
}

#[cfg(windows)]
impl Pending {
    pub fn launch(id: (u64, u64), banner: bool, target: String) -> Option<Self> {
        use windows::{Win32::{System::Com::*, UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL}}, core::{HSTRING, w}};
        let (tx, result) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("luma-notif-open".into()).spawn(move || unsafe {
            let co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let opened = if co.is_err() {
                false
            } else if target.starts_with(r"shell:AppsFolder\") {
                platform_win32::apps_index::activate_packaged_app(&target).is_ok()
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
            let _ = tx.send(opened);
            if co.is_ok() { CoUninitialize(); }
        }).ok()?;
        Some(Self { id, banner, result, start: std::time::Instant::now() })
    }

    pub fn poll(&self) -> Option<bool> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(std::sync::mpsc::TryRecvError::Empty) if self.start.elapsed().as_secs() < 10 => None,
            Err(_) => Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(!matches_process("code", "CodeHelper"));
        assert!(matches_installed("code", "Visual Studio Code"));
        assert!(!matches_installed("code", "Uninstall Visual Studio Code"));
        assert_eq!(target("WeChat alert", None), Target::Unknown);
    }
}
