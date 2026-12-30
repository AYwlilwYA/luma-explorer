use super::*;
use windows::core::{PCWSTR, w};

#[path = "system_targets.rs"]
mod directory;
pub(super) use directory::{SYSTEM_TARGETS, open_system_target, search_system_targets};

macro_rules! destinations {
    ($($name:ident => ($uri:literal $(, $classic:literal)?)),* $(,)?) => {
        #[derive(Debug,Clone,Copy,PartialEq,Eq)]
        pub(super) enum NativeTarget { $($name,)* }
        impl NativeTarget {
            pub(super) fn uri(self) -> PCWSTR {
                match self { $(Self::$name=>w!($uri),)* }
            }
            fn classic(self) -> Option<&'static str> {
                match self { $(Self::$name=>destinations!(@value $($classic)?),)* }
            }
        }
    };
    (@value $value:literal) => { Some($value) };
    (@value) => { None };
}

destinations! {
    Panel=>("ms-settings:", ""),
    System=>("ms-settings:about","sysdm.cpl"),
    Mouse=>("ms-settings:mousetouchpad","main.cpl"),
    MouseCursors=>("ms-settings:easeofaccess-mousepointer","main.cpl,,1"),
    Keyboard=>("ms-settings:typing","keyboard"),
    Network=>("ms-settings:network-status","/name Microsoft.NetworkAndSharingCenter"),
    Adapter=>("ms-settings:network-advancedsettings","ncpa.cpl"),
    Proxy=>("ms-settings:network-proxy","inetcpl.cpl,,4"),
    Wireless=>("ms-settings:network-wifi"),
    Bluetooth=>("ms-settings:bluetooth"),
    Printers=>("ms-settings:printers"),
    Devices=>("ms-settings:connecteddevices","/name Microsoft.DevicesAndPrinters"),
    Programs=>("ms-settings:appsfeatures","appwiz.cpl"),
    Startup=>("ms-settings:startupapps"),
    Power=>("ms-settings:powersleep","powercfg.cpl"),
    Sleep=>("ms-settings:powersleep","/name Microsoft.PowerOptions /page pagePlanSettings"),
    Sound=>("ms-settings:sound","mmsys.cpl,,0"),
    Microphone=>("ms-settings:sound","mmsys.cpl,,1"),
    SoundScheme=>("ms-settings:themes","mmsys.cpl,,2"),
    Mixer=>("ms-settings:apps-volume"),
    Screen=>("ms-settings:display"),
    Disk=>("ms-settings:storagesense"),
    User=>("ms-settings:yourinfo","/name Microsoft.UserAccounts"),
    Time=>("ms-settings:dateandtime","timedate.cpl"),
    Region=>("ms-settings:regionlanguage","intl.cpl"),
    Access=>("ms-settings:easeofaccess-display","/name Microsoft.EaseOfAccessCenter"),
    EaseInput=>("ms-settings:easeofaccess-keyboard"),
    Effects=>("ms-settings:easeofaccess-visualeffects"),
    Privacy=>("ms-settings:privacy"),
    Updates=>("ms-settings:windowsupdate"),
    History=>("ms-settings:windowsupdate-history"),
    Games=>("ms-settings:gaming-gamemode"),
    Captures=>("ms-settings:gaming-gamedvr"),
    Windows=>("ms-settings:multitasking"),
    Clipboard=>("ms-settings:clipboard"),
    Folders=>("ms-settings:","folders"),
    DefaultApps=>("ms-settings:defaultapps"),
    Personal=>("ms-settings:personalization"),
    Background=>("ms-settings:personalization-background"),
    Colors=>("ms-settings:colors"),
    Themes=>("ms-settings:themes"),
    DynamicLighting=>("ms-settings:personalization-lighting"),
    LockScreen=>("ms-settings:lockscreen"),
    TextInput=>("ms-settings:personalization-textinput"),
    Start=>("ms-settings:personalization-start"),
    Taskbar=>("ms-settings:taskbar"),
    Fonts=>("ms-settings:fonts","fonts"),
    FontSettings=>("ms-settings:fonts"),
    DeviceUsage=>("ms-settings:deviceusage"),
    PointerStyle=>("ms-settings:easeofaccess-mousepointer"),
    TextCursor=>("ms-settings:easeofaccess-cursor"),
    DesktopIcons=>("ms-settings:themes","desk.cpl,,0"),
    ScreenSaver=>("ms-settings:lockscreen","desk.cpl,,1"),
    ContrastThemes=>("ms-settings:easeofaccess-highcontrast"),
    ColorFilters=>("ms-settings:easeofaccess-colorfilter"),
}

impl NativeTarget {
    pub(super) fn label(self) -> &'static str {
        if self.classic().is_some() {
            "控制面板"
        } else {
            "系统设置"
        }
    }
    pub(super) fn try_classic(self) -> bool {
        let Some(args) = self.classic() else {
            return false;
        };
        let mut path = [0u16; 1024];
        let len = unsafe {
            windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut path))
        } as usize;
        if !(1..path.len()).contains(&len) {
            return false;
        }
        let dir = PathBuf::from(String::from_utf16_lossy(&path[..len]));
        if let Some(first) = args.split(',').next()
            && first.ends_with(".cpl")
            && !dir.join(first).is_file()
        {
            return false;
        }
        std::process::Command::new(dir.join("control.exe"))
            .current_dir(dir)
            .args(args.split_ascii_whitespace())
            .spawn()
            .is_ok()
    }
}

impl Page {
    pub(super) fn native_target(&self) -> NativeTarget {
        use NativeTarget as N;
        use Page::*;
        match self {
            Home | SystemCatalog(_) => N::Panel,
            Category(t) => match *t {
                0 => N::Power,
                1 => N::System,
                2 => N::Programs,
                3 => N::Personal,
                4 => N::Folders,
                5 => N::DefaultApps,
                6 => N::Devices,
                7 => N::Network,
                ACCOUNT => N::User,
                TIME => N::Time,
                GAMING => N::Games,
                ACCESS => N::Access,
                PRIVACY => N::Privacy,
                UPDATE => N::Updates,
                _ => N::Panel,
            },
            Personalize(item) => item.target(),
            Pointer => N::Mouse,
            Keyboard => N::Keyboard,
            Effects => N::Effects,
            Sound | Output => N::Sound,
            Input => N::Microphone,
            Mixer => N::Mixer,
            Displays | Display(..) => N::Screen,
            Storage | Disk(_) => N::Disk,
            Wifi | SavedWifi => N::Wireless,
            Terminal => N::FontSettings,
            Bluetooth => N::Bluetooth,
            Proxy => N::Proxy,
            Connections | Adapter(_) => N::Adapter,
            Installed | App(..) => N::Programs,
            Startup => N::Startup,
            Sleep => N::Sleep,
            Plans => N::Power,
            Theme => N::Themes,
            Bar | QuickTiles | TrayIcons | Stats => N::Taskbar,
            Visibility | Layout | Menu | ExtensionOrder(..) => N::Folders,
            Integration | DesktopMode | Defaults => N::DefaultApps,
            ShellTools => N::Panel,
            About => N::System,
            Printers | PrintQueue(_) => N::Printers,
            Multitasking => N::Windows,
            Clipboard => N::Clipboard,
            Profile => N::User,
            Clock => N::Time,
            Language => N::Region,
            GameMode => N::Games,
            Captures => N::Captures,
            AccessibleInput => N::EaseInput,
            Permissions => N::Privacy,
            UpdateStatus => N::Updates,
            UpdateHistory => N::History,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_panel_before_settings() {
        for (p, v) in [
            (Page::Pointer, "main.cpl"),
            (Page::Keyboard, "keyboard"),
            (Page::Installed, "appwiz.cpl"),
            (Page::Input, "mmsys.cpl,,1"),
            (Page::Personalize(PersonalPage::MouseCursors), "main.cpl,,1"),
        ] {
            assert_eq!(p.native_target().classic(), Some(v));
        }
        for p in [Page::Wifi, Page::Bluetooth, Page::Clipboard, Page::Startup] {
            assert_eq!(p.native_target().classic(), None);
        }
        for id in 0..=LAST_CATEGORY {
            let uri = unsafe { Page::entry(id).native_target().uri().to_string() }.unwrap();
            assert!(uri.starts_with("ms-settings:"));
        }
    }
}
