use shell_core::{StartMenuAction, SystemActionKind, suite_apps};
use shell_protocol::settings_page as page;

#[derive(Clone, Copy)]
pub struct Link {
    pub label: &'static str,
    pub page: usize,
}

pub const START: [Link; 2] = [
    Link {
        label: "Luma 设置",
        page: page::HOME,
    },
    Link {
        label: "已安装的应用",
        page: page::APPS,
    },
];
pub const CENTER: [Link; 3] = [
    Link {
        label: "打开 Luma 设置",
        page: page::HOME,
    },
    Link {
        label: "右键菜单设置",
        page: page::MENU,
    },
    Link {
        label: "\x1f顶栏与 Dock 设置",
        page: page::DOCK,
    },
];

pub fn uri(target: &str) -> Option<usize> {
    let target = target.trim();
    if !target
        .get(..12)
        .is_some_and(|p| p.eq_ignore_ascii_case("ms-settings:"))
    {
        return None;
    }
    let canonical = target.to_ascii_lowercase();
    let id = match canonical.as_str() {
        "ms-settings:yourinfo" => page::ACCOUNT,
        "ms-settings:dateandtime" | "ms-settings:regionlanguage" => page::TIME,
        "ms-settings:easeofaccess" => page::ACCESS,
        "ms-settings:privacy" => page::PRIVACY,
        _ => suite_apps::settings_page(&canonical)?,
    };
    Some(id)
}

pub fn start(action: &StartMenuAction) -> Option<usize> {
    match action {
        StartMenuAction::System(SystemActionKind::Settings) => Some(page::HOME),
        StartMenuAction::LaunchApp(path)
        | StartMenuAction::OpenUrl(path)
        | StartMenuAction::OpenPath(path) => uri(path),
        _ => None,
    }
}

pub fn pinned(id: &str) -> Option<usize> {
    Some(match id {
        "settings" => page::HOME,
        "wifi" => page::WIFI,
        "bluetooth" => page::BLUETOOTH,
        "display" => page::DISPLAY,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_links_open_home_once_and_sibling_routes_are_distinct() {
        for links in [&START[..], &CENTER[..]] {
            assert_eq!(links[0].page, page::HOME);
            for (i, link) in links.iter().enumerate() {
                assert!(
                    !links[..i]
                        .iter()
                        .any(|other| other.label == link.label || other.page == link.page)
                );
            }
        }
        assert_eq!(
            start(&StartMenuAction::System(SystemActionKind::Settings)),
            Some(page::HOME)
        );
        assert_eq!(pinned("settings"), Some(page::HOME));
        assert_eq!(
            start(&StartMenuAction::LaunchApp("ms-settings:".into())),
            Some(page::HOME)
        );
    }

    #[test]
    fn explicit_settings_pages_survive_start_and_pin_dispatch() {
        for (uri_name, expected) in [
            ("sound", page::SOUND),
            ("display", page::DISPLAY),
            ("network", page::NETWORK),
            ("network-wifi", page::WIFI),
            ("bluetooth", page::BLUETOOTH),
            ("apps-volume", page::MIXER),
            ("taskbar", page::DOCK),
            ("yourinfo", page::ACCOUNT),
            ("regionlanguage", page::TIME),
            ("dateandtime", page::TIME),
            ("privacy", page::PRIVACY),
            ("easeofaccess", page::ACCESS),
            ("about", page::ABOUT),
            ("printers", page::PRINTERS),
            ("network-wifisettings", page::SAVED_WIFI),
            ("connecteddevices", page::DEVICES),
            ("personalization", page::PERSONALIZATION),
            ("windowsupdate", page::UPDATE_STATUS),
            ("windowsupdate-history", page::UPDATE_HISTORY),
        ] {
            let path = format!("MS-SETTINGS:{uri_name}");
            assert_eq!(
                start(&StartMenuAction::OpenUrl(path.clone())),
                Some(expected)
            );
            assert_eq!(
                start(&StartMenuAction::OpenPath(path.clone())),
                Some(expected)
            );
            assert_eq!(start(&StartMenuAction::LaunchApp(path)), Some(expected));
        }
        assert_eq!(pinned("display"), Some(page::DISPLAY));
        assert_eq!(pinned("mic"), None);
        assert_eq!(
            [
                page::LAST,
                page::ACCOUNT,
                page::TIME,
                page::GAMING,
                page::ACCESS,
                page::PRIVACY,
                page::UPDATE
            ],
            [27, 28, 29, 30, 31, 32, 33]
        );
    }

    #[test]
    fn windows_only_targets_and_opaque_parameters_are_preserved() {
        for s in [
            "ms-settings:privacy-microphone",
            "ms-settings:display-advancedgraphics",
            "ms-settings:nightlight",
            "ms-settings:sound?device=1",
            "ms-settings:network-ethernet",
            "ms-settings:pen",
            "https://example.invalid/ms-settings:",
            "control.exe",
            "设置.lnk",
        ] {
            assert_eq!(start(&StartMenuAction::LaunchApp(s.into())), None);
        }
        assert_eq!(
            start(&StartMenuAction::CopyText("ms-settings:".into())),
            None
        );
        assert_eq!(
            start(&StartMenuAction::System(SystemActionKind::ControlPanel)),
            None
        );
    }
}
