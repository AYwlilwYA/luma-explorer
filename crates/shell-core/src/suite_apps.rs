use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuiteApp {
    Settings,
    TaskManager,
    Terminal,
}

impl SuiteApp {
    pub fn filename(self) -> &'static str {
        match self {
            Self::Settings => "luma-settings.exe",
            Self::TaskManager => "luma-taskmgr.exe",
            Self::Terminal => "luma-terminal.exe",
        }
    }

    // 只从当前应用所在的发布目录加载同套工具。
    pub fn installed_path(self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let path = exe.parent()?.join(self.filename());
        path.is_file().then_some(path)
    }

    pub fn launch(self, args: &[&str]) -> io::Result<()> {
        let path = self
            .installed_path()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, self.filename()))?;
        Command::new(path).args(args).spawn().map(|_| ())
    }
}

pub fn settings_page(uri: &str) -> Option<usize> {
    use shell_protocol::settings_page as page;
    if !uri.get(..12).is_some_and(|s| s.eq_ignore_ascii_case("ms-settings:")) {
        return None;
    }
    let normalized;
    let uri = if uri.bytes().any(|b| b.is_ascii_uppercase()) {
        normalized = uri.to_ascii_lowercase();
        normalized.as_str()
    } else { uri };
    let route = match uri {
        "ms-settings:" => page::HOME,
        "ms-settings:windowsupdate" => page::UPDATE_STATUS,
        "ms-settings:windowsupdate-history" => page::UPDATE_HISTORY,
        "ms-settings:display" => page::DISPLAY,
        "ms-settings:sound" => page::SOUND,
        "ms-settings:apps-volume" => page::MIXER,
        "ms-settings:powersleep" => page::SLEEP,
        "ms-settings:startupapps" => page::STARTUP,
        "ms-settings:appsfeatures" => page::APPS,
        "ms-settings:taskbar" => page::DOCK,
        "ms-settings:mousetouchpad" => page::MOUSE,
        "ms-settings:easeofaccess-keyboard" => page::KEYBOARD,
        "ms-settings:network-status" | "ms-settings:network" => page::NETWORK,
        "ms-settings:about" => page::ABOUT,
        "ms-settings:printers" => page::PRINTERS,
        "ms-settings:network-wifisettings" => page::SAVED_WIFI,
        "ms-settings:connecteddevices" => page::DEVICES,
        "ms-settings:personalization" => page::PERSONALIZATION,
        "ms-settings:network-proxy" => page::PROXY,
        "ms-settings:bluetooth" => page::BLUETOOTH,
        "ms-settings:network-wifi" => page::WIFI,
        _ => return None,
    };
    Some(route)
}

pub fn embedded_settings_tab(page: usize) -> usize {
    use shell_protocol::settings_page as target;
    match page {
        target::DISPLAY | 1 => 3,
        target::DOCK | 3 => 0,
        target::FILES | 4 => 4,
        target::MENU | 5 => 5,
        target::TAKEOVER => 6,
        _ => 1,
    }
}

fn terminal_command(exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("--cwd").arg(dir);
    cmd
}

// 将目录作为独立参数传递给终端。
pub fn open_terminal(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "仅支持有效的文件系统目录",
        ));
    }
    if let Some(exe) = SuiteApp::Terminal.installed_path()
        && terminal_command(&exe, dir).spawn().is_ok()
    {
        return Ok(());
    }
    Command::new("wt.exe")
        .arg("-d")
        .arg(dir)
        .spawn()
        .or_else(|_| Command::new("powershell.exe").current_dir(dir).spawn())
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_is_one_literal_argument() {
        let cmd = terminal_command(
            Path::new("luma-terminal.exe"),
            Path::new(r"D:\资料 A & B\项目"),
        );
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            vec!["--cwd", r"D:\资料 A & B\项目"]
        );
        assert!(open_terminal(Path::new("shell:ThisPc")).is_err());
    }
    #[test]
    fn unsupported_settings_keep_their_original_target() {
        for (uri, id) in [
            ("", 8),
            ("windowsupdate", 39),
            ("windowsupdate-history", 40),
            ("display", 10),
            ("sound", 9),
            ("taskbar", 21),
            ("network-proxy", 16),
            ("network-wifi", 18),
            ("bluetooth", 17),
            ("appsfeatures", 12),
            ("startupapps", 11),
            ("powersleep", 23),
            ("apps-volume", 15),
            ("mousetouchpad", 19),
            ("easeofaccess-keyboard", 20),
            ("network", 7),
            ("network-status", 7),
            ("about", 36),
            ("printers", 35),
            ("network-wifisettings", 34),
            ("connecteddevices", 6),
            ("personalization", 3),
        ] {
            assert_eq!(settings_page(&format!("ms-settings:{uri}")), Some(id));
            assert_eq!(settings_page(&format!("MS-SETTINGS:{uri}")), Some(id));
        }
        for uri in [
            "ms-settings:printers?device=1",
            "ms-settings:network-wifisettings#profile",
            "ms-settings:windowsdefender",
            "ms-settings:display-advancedgraphics",
            "ms-settings:privacy-microphone",
        ] {
            assert_eq!(settings_page(uri), None);
        }
    }
    #[test]
    fn embedded_fallback_respects_legacy_tab_order() {
        assert_eq!(embedded_settings_tab(10), 3);
        assert_eq!(embedded_settings_tab(21), 0);
        assert_eq!(embedded_settings_tab(8), 1);
        for id in 0..=shell_protocol::settings_page::LAST {
            assert!(embedded_settings_tab(id) < 7);
        }
    }
}
