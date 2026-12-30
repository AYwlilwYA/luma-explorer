use super::*;
#[path = "personalization.rs"]
mod personalization;
pub(super) use personalization::{
    PersonalPage, appearance_rows, appearance_snapshot, appearance_write,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use shell_protocol::settings_page as route;
pub(super) use shell_protocol::settings_page::HOME;
pub(super) const ACCOUNT: usize = FIRST_EXTRA;
pub(super) const TIME: usize = ACCOUNT + 1;
pub(super) const GAMING: usize = TIME + 1;
pub(super) const ACCESS: usize = GAMING + 1;
pub(super) const PRIVACY: usize = ACCESS + 1;
pub(super) const UPDATE: usize = PRIVACY + 1;
pub(super) const NAV: [usize; 12] = [
    HOME, 1, 6, 7, 3, 2, ACCOUNT, TIME, GAMING, ACCESS, PRIVACY, UPDATE,
];

fn metadata(tab: usize) -> Option<&'static crate::TabMeta> {
    if tab >= FIRST_EXTRA {
        EXTRA.get(tab - FIRST_EXTRA)
    } else {
        SETTINGS_TABS.get(tab)
    }
}
pub(super) fn tab_title(tab: usize) -> &'static str {
    metadata(tab).map_or("主页", |t| t.title)
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Page {
    Home,
    Category(usize),
    Sound,
    Output,
    Input,
    Mixer,
    Displays,
    Display(String, String),
    Sleep,
    Plans,
    Installed,
    Startup,
    App(u64, String),
    Theme,
    Personalize(PersonalPage),
    Bar,
    QuickTiles,
    TrayIcons,
    Stats,
    Visibility,
    Layout,
    Integration,
    DesktopMode,
    Defaults,
    Menu,
    ExtensionOrder(String, String),
    Pointer,
    Keyboard,
    Effects,
    Wifi,
    SavedWifi,
    Printers,
    PrintQueue(String),
    Terminal,
    SystemCatalog(usize),
    Bluetooth,
    Proxy,
    Connections,
    Storage,
    About,
    Disk(String),
    Adapter(String),
    ShellTools,
    Multitasking,
    Clipboard,
    Profile,
    Clock,
    Language,
    GameMode,
    Captures,
    AccessibleInput,
    Permissions,
    UpdateStatus,
    UpdateHistory,
}

impl Page {
    pub fn category(tab: usize) -> Self {
        if tab == HOME {
            Self::Home
        } else {
            Self::Category(if metadata(tab).is_some() {
                tab
            } else {
                TAB_COUNT - 1
            })
        }
    }
    pub fn entry(id: usize) -> Self {
        use Page::*;
        match id {
            route::SOUND => Sound,
            route::DISPLAY => Displays,
            route::STARTUP => Startup,
            route::APPS => Installed,
            route::OUTPUT => Output,
            route::MIC => Input,
            route::MIXER => Mixer,
            route::PROXY => Proxy,
            route::BLUETOOTH => Bluetooth,
            route::WIFI => Wifi,
            route::SAVED_WIFI => SavedWifi,
            route::PRINTERS => Printers,
            route::ABOUT => About,
            route::STATS => Stats,
            route::DESKTOP_MODE => DesktopMode,
            route::UPDATE_STATUS => UpdateStatus,
            route::UPDATE_HISTORY => UpdateHistory,
            route::MOUSE => Pointer,
            route::KEYBOARD => Keyboard,
            route::DOCK => Bar,
            route::PLAN => Plans,
            route::SLEEP => Sleep,
            route::FILES => Visibility,
            route::THEME => Theme,
            route::MENU => Menu,
            route::TAKEOVER => Integration,
            _ => Self::category(id),
        }
    }
    pub(super) fn live_source(&self) -> Option<(usize, u32)> {
        match self {
            Self::PrintQueue(_) => Some((6, 3000)),
            Self::Sound | Self::Output | Self::Input | Self::Mixer => Some((1, 1400)),
            Self::Integration | Self::DesktopMode => Some((5, 5_000)),
            Self::Category(6) | Self::Bluetooth => Some((bluetooth::LANE, 5000)),
            Self::Wifi | Self::SavedWifi => Some((7, 4000)),
            _ => None,
        }
    }
    pub fn tab(&self) -> usize {
        use Page::*;
        match self {
            Multitasking | Clipboard => 1,
            Profile => ACCOUNT,
            Clock | Language => TIME,
            GameMode | Captures => GAMING,
            AccessibleInput => ACCESS,
            Permissions => PRIVACY,
            UpdateStatus | UpdateHistory => UPDATE,
            Home | SystemCatalog(_) => HOME,
            Category(t) => *t,
            Sound | Output | Input | Mixer | Displays | Display(..) | About => 1,
            Sleep | Plans => 0,
            Startup | Installed | App(..) | Defaults => 2,
            Theme | Bar | QuickTiles | TrayIcons | Stats | Terminal | Personalize(_) => 3,
            Visibility | Layout => 4,
            Integration | DesktopMode | Menu | ExtensionOrder(..) | ShellTools => 5,
            Pointer | Keyboard | Effects | Printers | PrintQueue(_) => 6,
            Wifi | SavedWifi | Bluetooth | Proxy | Connections | Storage | Disk(_) | Adapter(_) => 7,
        }
    }
    // 将后台数据分组映射到侧栏分类。
    pub fn section(&self) -> usize {
        match self {
            Self::Storage | Self::Disk(_) => 1,
            Self::Bluetooth => 6,
            Self::Effects => ACCESS,
            _ => match self.tab() {
                0 => 1,
                4 | 5 => 3,
                other => other,
            },
        }
    }
    pub fn title(&self) -> &str {
        use Page::*;
        match self {
            Multitasking => "多任务处理",
            Clipboard => "剪贴板",
            Profile => "你的信息",
            Clock => "日期和时间",
            Language => "语言和区域",
            GameMode => "游戏模式和游戏栏",
            Captures => "屏幕截图和录制",
            AccessibleInput => "键盘辅助",
            Permissions => "应用权限",
            UpdateStatus => "更新状态",
            UpdateHistory => "更新历史记录",
            Home => "主页",
            Category(t) => tab_title(*t),
            Sound => "声音",
            Output => "输出设备",
            Input => "麦克风",
            Mixer => "音量混合器",
            Displays => "显示器",
            Display(_, label) | App(_, label) => label,
            Sleep => "屏幕和睡眠",
            Plans => "电源计划",
            Startup => "启动项",
            Installed => "已安装的应用",
            Theme => "Luma 主题与动效",
            Personalize(section) => section.title(),
            Bar => "状态栏与 Dock",
            QuickTiles => "编辑控制中心",
            TrayIcons => "状态栏图标",
            Stats => "实时监控",
            Visibility => "文件可见性",
            Layout => "布局与窗格",
            Integration => "系统接管",
            DesktopMode => "桌面接管模式",
            Defaults => "默认应用与打开方式",
            Menu => "右键菜单",
            ExtensionOrder(_, name) => name,
            Pointer => "鼠标",
            Keyboard => "键盘",
            Effects => "视觉效果",
            Wifi => "Wi-Fi",
            SavedWifi => "已保存的网络",
            Printers => "打印机和扫描仪",
            PrintQueue(name) => name,
            Terminal => "终端字体",
            SystemCatalog(n) => directory::category(*n),
            Bluetooth => "蓝牙",
            Proxy => "代理",
            Connections => "网络连接",
            Storage => "存储空间",
            About => "关于本机",
            Disk(_) => "磁盘属性",
            Adapter(_) => "网络属性",
            ShellTools => "快捷键与诊断",
        }
    }
    pub(super) fn is_takeover(&self) -> bool {
        matches!(self, Self::Integration | Self::DesktopMode)
    }
    pub fn parent(&self) -> Option<Self> {
        use Page::*;
        Some(match self {
            Home => return None,
            SavedWifi => Wifi,
            QuickTiles | TrayIcons => Bar,
            DesktopMode => Integration,
            ExtensionOrder(..) => Menu,
            SystemCatalog(0) => Home,
            SystemCatalog(_) => SystemCatalog(0),
            Category(0) => Category(1),
            Category(4 | 5) => Category(3),
            Personalize(section) => section.parent(),
            Category(_) => Home,
            Storage => Category(1),
            Bluetooth => Category(6),
            Effects => Category(ACCESS),
            Input | Output | Mixer => Sound,
            Display(..) => Displays,
            App(..) => Installed,
            Disk(_) => Storage,
            PrintQueue(_) => Printers,
            Adapter(_) => Connections,
            _ => Category(self.tab()),
        })
    }
    pub fn control(c: &Control) -> Self {
        use Page::*;
        let id = c.id.as_str();
        match id.split('/').next() {
            Some("appearance") => Personalize(PersonalPage::owner(id)),
            Some("personal" | "sys") => match id.split('/').nth(1) {
                Some("account") => Profile,
                Some("clock") => Clock,
                Some("language") => Language,
                Some("game") => GameMode,
                Some("capture") => Captures,
                Some("multi") => Multitasking,
                Some("clipboard") => Clipboard,
                Some("access") => AccessibleInput,
                Some("privacy") => Permissions,
                Some("update") => UpdateStatus,
                Some("history") => UpdateHistory,
                _ => About,
            },
            Some("audio") if id.starts_with("audio/out/") => Output,
            Some("audio") => Input,
            Some("mixer") => Mixer,
            Some("display") => {
                let (device, label) = if id.ends_with("/brightness") || id.ends_with("/contrast") {
                    (
                        id.rsplit_once('/').unwrap().0,
                        c.title.rsplit_once(" · ").map_or(c.title.as_str(), |s| s.0),
                    )
                } else {
                    (id, c.title.as_str())
                };
                Display(device.into(), label.into())
            }
            Some("power") => Sleep,
            Some("input") => match id {
                "input/repeat" | "input/delay" | "input/caret" | "input/cues" => Keyboard,
                "input/animate" | "input/drag" => Effects,
                _ => Pointer,
            },
            _ if id.starts_with("device/wifi/") => Wifi,
            _ if id.starts_with("device/bt/") => Bluetooth,
            Some("about") => About,
            _ if id.starts_with("device/disk/") => match id["device/disk/".len()..].split_once('/')
            {
                Some((letter, _)) => Disk(letter.into()),
                None => Storage,
            },
            _ if id.starts_with("device/if/") => match id["device/if/".len()..].split_once('/') {
                Some((key, _)) => Adapter(key.into()),
                None => Connections,
            },
            _ => Connections,
        }
    }
    pub fn setting(key: &str) -> Self {
        use Page::*;
        match key {
            "theme_mode" | "motion_level" | "show_desktop_icons" => Theme,
            "topbar_bottom"
            | "start_anchor"
            | "dock_style"
            | "peek_occlusion_mode"
            | "dock_maximize_mode"
            | "secondary_dock_delay_ms"
            | "merge_brightness"
            | "clock_show_seconds"
            | "clock_show_date"
            | "clock_show_year"
            | "clock_show_weekday"
            | "show_notification_center" => Bar,
            k if k.starts_with("monitor_") => Stats,
            k if k.starts_with("tray_show_") => TrayIcons,
            "show_hidden" | "show_system" | "show_extensions" => Visibility,
            "restore_tabs_on_startup"
            | "show_checkboxes"
            | "recursive_folder_sizes"
            | "compact_rows"
            | "preview_open"
            | "show_nav_pane" => Layout,
            "takeover_win_i" => ShellTools,
            "enable_alt_space_hotkey" | "enable_input_log" | "snap_zones" | "hot_corners" => ShellTools,
            _ => Menu,
        }
    }
    pub fn app(a: &sys_backend::InstalledAppEntry) -> Self {
        let mut h = DefaultHasher::new();
        (&a.name, &a.publisher, &a.version, &a.uninstall_cmd).hash(&mut h);
        Self::App(h.finish(), a.name.clone())
    }
    pub fn no_data(&self) -> &'static str {
        use Page::*;
        match self {
            Wifi => "未检测到可控制的 Wi-Fi 设备",
            Bluetooth => "未检测到可控制的蓝牙设备",
            Mixer => "暂无音频会话，播放声音后按 F5 刷新",
            App(..) | Display(..) | Adapter(_) | Disk(_) => {
                "此项目已不可用，请返回列表或按 F5 刷新"
            }
            Startup => "没有找到登录启动项",
            Installed => "没有找到可管理的桌面应用",
            _ => "暂无可用项目，按 F5 重新读取",
        }
    }
}

fn output(data: &Data) -> String {
    data.media
        .iter()
        .find(|c| c.id.starts_with("audio/out/level"))
        .and_then(|c| c.value.as_ref().ok())
        .map_or_else(
            || "扬声器、麦克风和应用音量".into(),
            |v| {
                if data
                    .media
                    .iter()
                    .any(|c| c.id.starts_with("audio/out/mute") && c.value == Ok(1))
                {
                    "扬声器已静音".into()
                } else {
                    format!("输出音量  {v}%   ·   麦克风和应用音量")
                }
            },
        )
}
fn links(page: &Page, data: &Data) -> Vec<Row> {
    use LumaIcon as I;
    use Page::*;
    let mut result = Vec::new();
    let mut link = |next: Page, glyph: LumaIcon, hint: &str| {
        let mut row = Row::new(
            page.tab(),
            next.title(),
            hint,
            Widget::Link(glyph, Action::Visit(next.clone())),
        );
        row.id = 100_000_000 + result.len() as u32;
        result.push(row);
    };
    let monitor = || {
        data.displays
            .first()
            .map_or("亮度、对比度和显示模式", |c| c.detail.as_str())
    };
    let about = data
        .details
        .iter()
        .find(|c| c.id == "about/version")
        .map_or("Windows 版本、设备规格和运行时间", |c| {
            c.detail.as_str()
        });
    let storage = data
        .details
        .iter()
        .find(|c| c.id.starts_with("device/disk/"))
        .map_or_else(
            || "查看本地磁盘和可用空间".to_string(),
            |c| format!("{}  ·  {}", c.title, c.detail),
        );
    let network = data
        .details
        .iter()
        .find(|c| c.id.starts_with("device/if/"))
        .map_or_else(
            || "网卡、IP 地址、网关和 DNS".into(),
            |c| {
                format!(
                    "{}  ·  {}",
                    c.title,
                    c.detail.split("  ·  发送").next().unwrap_or(&c.detail)
                )
            },
        );
    match page {
        Bar => {
            link(QuickTiles, I::ControlCenter, "");
            link(TrayIcons, I::ViewGrid, "");
        }
        Home => {
            link(Wifi, I::Wifi, "连接附近网络、管理已保存的网络");
            link(Sound, I::Volume, &output(data));
            link(Displays, I::ThisPc, monitor());
            link(Integration, I::ThisPc, "终端、任务管理器、桌面和文件管理器");
            link(DesktopMode, I::ShowDesktop, "原生、混合与完全接管，管理登录自启");
            link(Bar, I::ShowDesktop, "停靠位置、图标与状态栏");
            link(Visibility, I::Folder, "文件可见性、列表与窗格");
            link(Menu, I::DualPane, "Shell 扩展与菜单项目");
            link(Terminal, I::Rename, "等宽字体与终端文字");
            link(Bluetooth, I::Bluetooth, "已配对设备和添加设备");
            link(Connections, I::Network, &network);
            link(
                Sleep,
                I::FocusMoon,
                data.plans
                    .iter()
                    .find(|p| p.active)
                    .map_or("调整闲置时间", |p| p.label.as_str()),
            );
            link(
                Installed,
                I::ViewGrid,
                &if data.installed.is_empty() {
                    "管理桌面应用".into()
                } else {
                    format!(
                        "{} 个桌面应用",
                        data.installed
                            .iter()
                            .filter(|a| !a.system_component)
                            .count()
                    )
                },
            );
            link(Category(3), I::Settings, "背景、颜色、光标与 Luma 外观");
            link(Storage, I::Drive, &storage);
            link(About, I::Monitor, about);
            link(Clock, I::FocusMoon, "日期、时区和时间格式");
            link(Category(6), I::ControlCenter, "蓝牙、打印机、鼠标与键盘");
            link(Startup, I::ShowDesktop, "管理登录 Windows 时运行的程序");
            link(Category(UPDATE), I::Refresh, "查看更新状态和历史记录");
            link(ShellTools, I::DualPane, "工作区、窗口布局与快捷键");
            link(SystemCatalog(0), I::Settings, "按分类查找仅系统提供的选项");
        }
        Category(1) => {
            link(Sound, I::Volume, &output(data));
            link(Displays, I::ThisPc, monitor());
            link(Category(0), I::Battery, "屏幕关闭时间、睡眠和电源计划");
            link(Storage, I::Drive, &storage);
            link(Multitasking, I::DualPane, "窗口贴靠与排列");
            link(Clipboard, I::Copy, "历史记录与跨设备同步状态");
            link(About, I::Monitor, about);
        }
        Sound => {
            link(Output, I::Volume, "扬声器、耳机和默认通信设备");
            link(Input, I::Mic, "录音设备和默认输入");
            link(Mixer, I::ControlCenter, "分别调整各个应用的播放音量");
        }
        Displays => {
            let mut seen = std::collections::HashSet::new();
            for c in &data.displays {
                let target = Page::control(c);
                if seen.insert(target.clone()) {
                    link(target, I::ThisPc, &c.detail);
                }
            }
        }
        Category(2) => {
            link(Installed, I::ViewGrid, "查看应用、版本、发布者和卸载选项");
            link(Defaults, I::File, "按扩展名查看 Windows 默认应用，选择 Luma 内的打开方式");
            link(Startup, I::ShowDesktop, "管理登录 Windows 时运行的程序");
        }
        Installed => {
            for a in data
                .installed
                .iter()
                .filter(|a| data.include_components || !a.system_component)
            {
                link(Page::app(a), I::ViewGrid, &data.app_sort.detail(a));
            }
        }
        Category(0) => {
            link(Sleep, I::FocusMoon, "接通电源和使用电池时的超时设置");
            link(Plans, I::Battery, "查看和切换当前的电源计划");
        }
        Personalize(section) => return section.rows(data),
        Category(3) => {
            for item in PersonalPage::ROOT {
                link(Personalize(item), item.icon(), &item.summary(data));
            }
            link(Theme, I::Settings, "深浅色、界面动画和桌面图标");
            link(Terminal, I::Rename, "终端等宽字体");
            link(Bar, I::ShowDesktop, "托盘图标、触摸键盘、笔菜单和状态栏布局");
            link(Stats, I::ControlCenter, "状态栏的处理器、内存和网络速率");
            link(
                Category(4),
                I::Folder,
                "Luma 文件管理器、标签页、视图和窗格",
            );
            link(
                Category(5),
                I::DualPane,
                "Luma 右键菜单、系统接管、快捷键与诊断",
            );
        }
        Category(4) => {
            link(Visibility, I::File, "隐藏文件、系统文件和扩展名");
            link(Layout, I::DualPane, "恢复标签、列表、导航栏、预览和动效");
        }
        Category(5) => {
            link(Menu, I::MoreDots, "扩展、快捷操作和彩色标签");
            link(Integration, I::ThisPc, "选择由 Luma 接管的系统功能");
            link(ShellTools, I::Settings, "Win+I、Alt+Space 和 Shell 诊断日志");
        }
        Pointer => link(
            Personalize(PersonalPage::MouseCursors),
            I::Up,
            "指针方案、颜色、大小和文本光标",
        ),
        Keyboard => link(
            Personalize(PersonalPage::TextCursor),
            I::Rename,
            "插入光标、颜色和指示器",
        ),
        Category(6) => {

            link(Printers, I::Printer, "查看队列、打印首选项和默认打印机");
            link(Output,I::Volume,"扬声器、耳机与通话输出");
            link(Input,I::Mic,"麦克风、输入音量和通话输入");
            link(Displays,I::Monitor,"显示设备、亮度与对比度");
            link(Pointer, I::ControlCenter, "指针速度、滚动和定位");
            link(Keyboard, I::Rename, "重复速度、延迟、光标和快捷键");
        }
        Category(ACCOUNT) => link(Profile, I::ThisPc, "当前用户、个人目录和登录环境"),
        Category(TIME) => {
            link(Clock, I::FocusMoon, "本地时间、时区和时间格式");
            link(Language, I::Rename, "语言、计量单位和每周第一天");
        }
        Category(GAMING) => {
            link(GameMode, I::ControlCenter, "游戏模式和手柄快捷方式");
            link(Captures, I::Monitor, "查看游戏捕获设置");
        }
        Category(ACCESS) => {
            link(Effects, I::PreviewPane, "系统动画和窗口拖动");
            link(AccessibleInput, I::Rename, "粘滞键、切换键和输入辅助");
        }
        Category(PRIVACY) => link(Permissions, I::File, "查看本机应用访问权限状态"),
        Category(UPDATE) => {
            link(UpdateStatus, I::Refresh, "查看本机的更新状态");
            link(UpdateHistory, I::File, "查看近期系统更新的安装记录");
        }
        Category(7) => {
            link(Wifi, I::Wifi, "当前连接、可用网络和已知网络");
            link(Connections, I::Network, &network);
            link(Proxy, I::Ethernet, "切换已配置的手动代理");
        }
        _ => {}
    }
    if matches!(page,Category(4)) {
        let mut options=Row::new(4,"文件夹选项","启动位置、打开方式、视图模板、索引和右键菜单",
            Widget::Link(I::Folder,Action::FolderOptions));
        options.id=100_000_000+result.len() as u32;
        result.insert(0,options);
    }
    if matches!(page,Category(6)) {
        for (i,t) in targets::SYSTEM_TARGETS.iter().enumerate().filter(|(_,t)| t.category=="蓝牙和其他设备"
            && !matches!(t.title,"蓝牙"|"已连接设备"|"打印机和扫描仪"|"鼠标"|"键盘")) {
            let glyph=match t.title {
                "USB 设备"=>I::Usb,"摄像头"=>I::PreviewPane,"触控板"|"触摸"=>I::ControlCenter,
                "笔和 Windows Ink"|"笔快捷键"=>I::Rename,"手机连接"=>I::Network,
                "自动播放"=>I::Drive,_=>I::Settings,
            };
            let hint=match t.title{
                "已连接设备"=>"查看和添加外围设备","摄像头"=>"预览与图像设置，需 Windows 11",
                "触控板"=>"轻触、滚动与多指手势","触摸"=>"触控手势和反馈","笔和 Windows Ink"=>"手写和触控笔设置",
                "笔快捷键"=>"自定义按键操作","旋钮设备"=>"选择旋转和按下操作","自动播放"=>"连接存储设备时的操作",
                "USB 设备"=>"连接通知与充电","手机连接"=>"管理移动设备","设备附加设置"=>"查看厂商提供的选项",
                _ if !t.note.is_empty()=>t.note,_=>t.aliases,
            };
            let mut row=Row::new(6,t.title,format!("Windows  ·  {hint}"),Widget::Link(glyph,Action::External(i))).at(Category(6));
            row.id=210_000_000+i as u32*8;
            result.push(row);
        }
    }
    result
}
fn search_links(query: &str) -> Vec<Row> {
    use Page::*;
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let terms: Vec<_> = query.split_whitespace().collect();
    let pages = [
        (Multitasking, "分屏 贴靠 窗口排列 snap"),
        (Clipboard, "剪贴板 历史 同步 Win+V"),
        (Profile, "账户 用户 用户名 登录 account"),
        (Clock, "日期 时间 时区 小时制 clock"),
        (Language, "语言 区域 每周 公制 language"),
        (GameMode, "游戏模式 游戏栏 手柄 xbox game bar"),
        (Captures, "游戏录制 截屏 捕获"),
        (AccessibleInput, "辅助功能 粘滞键 切换键"),
        (Permissions, "隐私 麦克风权限 相机权限 安全中心 防火墙 防病毒 TPM Defender"),
        (UpdateStatus, "Windows 更新状态 update"),
        (UpdateHistory, "Windows 更新历史 记录 补丁"),
        (Sound, "音频 声音 sound audio"),
        (Printers, "打印机 扫描仪 默认 队列 首选项 printer scanner"),
        (Output, "扬声器 音箱 耳机 输出音量"),
        (Input, "录音 输入设备 话筒 麦克风"),
        (Mixer, "应用音量 音量合成器 混音器"),
        (Displays, "显示 屏幕 显示器亮度 分辨率 display"),
        (Sleep, "息屏 睡眠 超时 休眠"),
        (Plans, "电源模式 供电方案"),
        (Installed, "卸载程序 安装软件 应用列表 排序 安装日期 占用大小 发布者"),
        (Startup, "开机启动 自启 登录启动项"),
        (Theme, "深色模式 浅色模式 动画效果 个性化"),
        (Bar, "任务栏 状态栏 Dock"),
        (QuickTiles, "控制中心布局 磁贴"),
        (TrayIcons, "托盘图标 触摸键盘 笔菜单"),
        (Stats, "实时网速"),
        (Visibility, "隐藏文件 扩展名 后缀名"),
        (Layout, "预览窗格 启动恢复 导航栏"),
        (DesktopMode, "桌面接管 原生桌面 混合模式 完全接管 仅体验一次 登录自启 explorer desktop mode"),
        (Integration, "接管 替代 终端 任务管理器 桌面 任务栏 dock 文件管理器 explorer taskmgr terminal takeover"),
        (Defaults, "默认应用 打开方式 文件关联 扩展名 后缀名 默认程序 open with"),
        (Menu, "上下文菜单 右键"),
        (ShellTools, "启动器 快捷键 Win+I 日志"),
        (Pointer, "光标速度 指针 鼠标 滚轮"),
        (Keyboard, "按键 重复 键盘"),
        (Effects, "减少动画"),
        (Wifi, "wifi wi-fi 无线网络 无线网 可用网络 附近网络 连接 扫描"),
        (SavedWifi, "已保存的网络 已知网络 忘记网络 已保存 wifi wi-fi"),
        (Terminal, "终端 字体 JetBrains Mono Consolas 等宽 terminal font"),
        (SystemCatalog(0), "更多系统选项 Windows 设置 控制面板"),
        (Bluetooth, "蓝牙 bluetooth 配对 添加设备"),
        (Proxy, "代理服务器 proxy"),
        (
            Connections,
            "以太网 网络状态 IP 地址 IPv4 IPv6 默认网关 DNS 网络属性 适配器 网卡",
        ),
        (Storage, "磁盘属性 空间 硬盘 存储 驱动器 容量"),
        (
            About,
            "关于 系统信息 设备规格 本机 电脑配置 Windows 版本 处理器 CPU RAM 内存",
        ),
    ];
    let mut hits = Vec::new();
    for (page, alias) in (0..TAB_COUNT)
        .chain(FIRST_EXTRA..=LAST_CATEGORY)
        .map(|n| (Category(n), ""))
        .chain(
            PersonalPage::ALL
                .into_iter()
                .map(|item| (Personalize(item), item.alias())),
        )
        .chain(pages)
    {
        let title = page.title().to_lowercase();
        let alias = if page == Category(1) {
            "显示与声音"
        } else {
            alias
        };
        let index = format!("{title} {alias}").to_lowercase();
        if !terms.iter().all(|term| index.contains(term)) {
            continue;
        }
        let mut row = Row::new(
            page.tab(),
            page.title(),
            format!("{}  ›  {}", tab_title(page.section()), page.title()),
            Widget::Link(match page {
                Wifi | SavedWifi => LumaIcon::Wifi,
                DesktopMode => LumaIcon::ShowDesktop,
                Terminal => LumaIcon::Rename,
                Sound | Mixer | Output => LumaIcon::Volume,
                Bluetooth => LumaIcon::Bluetooth,
                _ => LumaIcon::Folder,
            }, Action::Visit(page.clone())),
        )
        .at(page.clone());
        if matches!(page, Category(_)) {
            row.detail = metadata(page.tab()).map_or("", |t| t.subtitle).into();
        }
        row.id = 100_000_000 + hits.len() as u32;
        hits.push((
            if title == query {
                0
            } else if title.contains(&query) {
                1
            } else {
                2
            },
            row,
        ));
    }
    hits.sort_by_key(|(score, _)| *score);
    hits.into_iter().map(|(_, row)| row).collect()
}

#[derive(Clone, Debug)]
pub(super) struct ReturnPoint {
    page: Page,
    query: String,
    offset: f32,
    selected: Option<(Page, String, String)>,
}
impl ReturnPoint {
    fn capture(page: &Page, query: &str, offset: f32, selected: Option<&Row>) -> Self {
        Self {
            page: page.clone(),
            query: query.into(),
            offset,
            selected: selected.map(|r| (r.page.clone(), r.title.clone(), r.key())),
        }
    }
    fn locate(&self, rows: &[Row], visible: &[usize]) -> Option<usize> {
        let (page, title, key) = self.selected.as_ref()?;
        visible.iter().position(|&i| {
            let r = &rows[i];
            &r.page == page && &r.title == title && &r.key() == key
        })
    }
}
fn device_path(page:&Page,previous:Option<&Page>)->bool{
    matches!(page,Page::Output|Page::Input|Page::Displays) && matches!(previous,Some(Page::Category(6)|Page::Bluetooth))
}

impl AppState {
    pub(super) fn device_shortcut(&self)->bool{
        let mut path=self.history.iter().rev().take_while(|p|p.query.is_empty()).map(|p|&p.page);
        if matches!(self.page,Page::Display(..)){
            return path.next()==Some(&Page::Displays) && device_path(&Page::Displays,path.next());
        }
        device_path(&self.page,path.next())
    }
    pub(super) fn active_section(&self)->usize{
        if self.device_shortcut(){6}else{self.page.section()}
    }
    pub(super) fn filter_rows(&mut self) {
        self.rows.truncate(self.catalog_len);
        self.visible = if self.search.text.trim().is_empty() {
            let mut items = match self.page {
                Page::SystemCatalog(n) => directory::rows(n),
                Page::Terminal => self.fonts.rows.clone(),
                Page::Integration => self.takeover.rows(),
                Page::DesktopMode => self.takeover.desktop_rows(),
                Page::ExtensionOrder(ref id, _) => self.files_prefs.menu_layout.details(
                    &self.page, id, &self.files_prefs.menu_options,
                ),
                Page::Defaults => self.defaults.rows(),
                Page::Category(6) | Page::Bluetooth => {
                    let mut links = links(&Page::Category(6), &self.data);
                    self.bluetooth.rows(&self.data, &mut links)
                }
                Page::Printers => self.printers.rows(),
                Page::PrintQueue(ref name) => self.printers.queue_rows(name),
                Page::Wifi | Page::SavedWifi => self.wireless.rows(&self.page),
                _ => links(&self.page, &self.data),
            };
            if self.page == Page::Installed {
                let app_count = items.len();
                let components = self
                    .data
                    .installed
                    .iter()
                    .filter(|a| a.system_component)
                    .count();
                if components != 0 {
                    let detail = format!(
                        "{} 个应用   ·   {} 个系统组件",
                        self.data.installed.len() - components,
                        components
                    );
                    let mut row = Row::new(
                        2,
                        "显示系统组件",
                        detail,
                        Widget::Toggle(self.data.include_components, Action::ShowComponents),
                    )
                    .at(Page::Installed);
                    row.id = 99_999_990;
                    items.insert(0, row);
                }
                if !self.data.installed.is_empty() {
                    items.splice(0..0, self.data.app_sort.controls(app_count));
                }
            }
            self.rows.extend(items);
            let mut visible: Vec<_> = (self.catalog_len..self.rows.len()).collect();
            if self.page == Page::Wifi {
                visible.splice(0..0, (0..self.catalog_len).filter(|&i|
                    self.rows[i].page == Page::Wifi && self.wireless.show_radio(&self.rows[i])));

            } else if self.page == Page::Sound {
                let active = (0..self.catalog_len).filter(|&n| matches!(&self.rows[n].widget,
                    Widget::Range(c) if c.id.starts_with("audio/out/level") || c.id.starts_with("audio/in/level")));
                visible.splice(0..0, active);
            }
            if let Page::Personalize(section) = self.page {
                let controls = (0..self.catalog_len).filter(|&n| {
                    let row = &self.rows[n];
                    row.page == self.page || section.shares(row)
                });
                visible.splice(0..0, controls);
            } else if matches!(self.page, Page::Pointer | Page::Keyboard) {
                visible.splice(
                    0..0,
                    (0..self.catalog_len).filter(|&n| self.rows[n].page == self.page),
                );
            } else if !matches!(self.page,Page::Wifi|Page::Bluetooth|Page::Category(6)) {
                visible.extend((0..self.catalog_len).filter(|&n| self.rows[n].page == self.page));
            }
            visible
        } else {
            let mut found = filtered(&self.rows, self.page.tab(), &self.search.text);
            let mut primary = 0;
            for link in search_links(&self.search.text) {
                found.retain(|&i| self.rows[i].page!=link.page || self.rows[i].title!=link.title);
                if link.page==Page::Wifi {
                    found.insert(0,self.rows.len());
                    primary+=1;
                    self.rows.push(link);
                    continue;
                }
                if link.title.eq_ignore_ascii_case(self.search.text.trim()) {
                    found.insert(primary, self.rows.len());
                    primary += 1;
                } else {
                    found.push(self.rows.len());
                }
                self.rows.push(link);
            }
            directory::append_results(&self.search.text, &mut self.rows, &mut found);
            if self.page == Page::Installed {
                app_sort::group_results(&mut self.rows, &mut found, self.data.app_sort);
            }
            found
        };
        self.selected = self.selected.filter(|&i| i < self.visible.len());
    }
    pub(super) fn remember(&mut self) {
        if !matches!(
            self.page,
            Page::App(..) | Page::Display(..) | Page::Disk(_) | Page::Adapter(_)
        ) {
            self.positions
                .insert(self.page.clone(), self.scroll.target());
        }
    }
    pub(super) fn restore_position(&mut self) {
        self.scroll.set_max_scroll(self.max_scroll());
        self.scroll
            .jump_to(*self.positions.get(&self.page).unwrap_or(&0.));
        self.scroll_overscroll.reset();
        self.last_scroll_y = self.scroll.offset();
    }
    pub(super) fn clear_query(&mut self) {
        self.search.clear();
        self.selected = None;
        self.filter_rows();
        self.restore_position();
    }
    pub(super) fn switch_tab(&mut self, n: usize) {
        self.follow(Page::entry(n));
    }
    fn position(&self) -> ReturnPoint {
        let selected = self
            .selected
            .and_then(|n| self.visible.get(n))
            .map(|&i| &self.rows[i]);
        ReturnPoint::capture(
            &self.page,
            &self.search.text,
            self.scroll.target(),
            selected,
        )
    }
    fn save_position(&mut self) {
        let point = self.position();
        if self.history.len() >= 24 {
            self.history.remove(0);
        }
        self.history.push(point);
    }
    pub(super) fn follow(&mut self, page: Page) {
        if let Page::App(key, _) = page {
            self.open_app_popup(key);
            return;
        }
        self.future.clear();
        if self.page != page || !self.search.text.is_empty() {
            self.save_position();
        }
        self.visit(page, true, None);
    }
    pub(super) fn forward(&mut self) {
        if let Some(next) = self.future.pop() {
            self.save_position();
            self.visit(next.page.clone(), true, Some(next));
        }
    }
    pub(super) fn breadcrumb(&mut self, page: Page) {
        self.history.clear();
        self.future.clear();
        self.visit(page, false, None);
    }
    fn visit(&mut self, page: Page, forward: bool, restore: Option<ReturnPoint>) {
        if self.search.text.trim().is_empty() {
            self.remember();
        }
        self.hover_deck.set_pressed(None);
        self.hover_deck.set_hovered(None);
        self.popup.panel.close();
        self.ripples.page_changed();
        self.wireless.collapse();
        self.defaults.field.set_focused(false);
        self.printers.leave_queue();
        self.search_menu.close();
        self.choice_actions.clear();
        self.bluetooth.dismiss();
        self.page = page;
        if self.page==Page::QuickTiles { self.start_job(3,None); }
        if self.page == Page::Defaults { self.refresh_defaults(); }
        if self.page == Page::Terminal { self.request_fonts(None); }
        if self.page.is_takeover() { self.refresh_takeover(); }
        self.dragging = None;
        self.audio_stream = None;
        self.scrollbar = None;
        self.pressed_id = None;
        self.confirm = None;
        self.focus_search(false);
        if let Some(previous) = restore {
            self.search.clear();
            self.search.insert_str(&previous.query);
            self.filter_rows();
            self.selected = previous.locate(&self.rows, &self.visible);
            self.scroll.set_max_scroll(self.max_scroll());
            self.scroll.jump_to(previous.offset);
            self.scroll_overscroll.reset();
        self.last_scroll_y = self.scroll.offset();
            if !previous.query.is_empty() {
                self.focus_search(true);
            }
        } else {
            self.clear_query();
        }
        self.schedule_live();
        self.page_transition.trigger(if forward { 1. } else { -1. });
        self.tab_indicator
            .set_target(self.nav_y(self.active_section()), self.nav_h());
        self.render();
    }
    pub(super) fn back(&mut self) {
        if !self.search.text.is_empty() || self.search.focused {
            self.focus_search(false);
            self.clear_query();
            self.render();
        } else if let Some(previous) = self.history.pop() {
            self.future.push(self.position());
            self.visit(previous.page.clone(), false, Some(previous));
        } else if let Some(parent) = self.page.parent() {
            self.future.push(self.position());
            self.visit(parent, false, None);
        }
    }
    pub(super) fn locate(&mut self, idx: usize) {
        if let Some(action @ Action::SystemUi(SystemUi::AddDevice|SystemUi::Devices))=self.rows.get(idx).and_then(Row::action) {
            self.execute_action(action);
            return;
        }
        if idx >= self.catalog_len
            || self
                .rows
                .get(idx)
                .is_some_and(|r| matches!(r.widget, Widget::Link(..)))
        {
            if let Some(action @ (Action::Visit(_) | Action::External(_))) = self.rows.get(idx).and_then(Row::action) {
                self.execute_action(action);
            }
            return;
        }
        self.follow(self.rows[idx].page.clone());
        if let Some(n) = self.visible.iter().position(|&i| i == idx) {
            self.selected = Some(n);
            self.show_selected(n);
            self.render();
        }
    }
    pub(super) fn on_home(&self) -> bool {
        self.page == Page::Home && self.search.text.trim().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn return_points_keep_home_and_search_origin() {
        let home = ReturnPoint::capture(&Page::Home, "", 112., None);
        assert_eq!(home.page, Page::Home);
        assert_eq!(home.offset, 112.);
        let mut rows = catalog(
            &Data::default(),
            &ShellConfig::default(),
            &FilesPrefs::default(),
        );
        let first = filtered(&rows, HOME, "显示隐藏文件")[0];
        let prev = ReturnPoint::capture(&Page::Theme, "显示隐藏文件", 78., Some(&rows[first]));
        rows.reverse();
        let visible = filtered(&rows, HOME, &prev.query);
        assert_eq!(prev.page, Page::Theme);
        assert_eq!(prev.locate(&rows, &visible), Some(0));
        assert_eq!(prev.locate(&rows, &[]), None);
    }
    #[test]
    fn entry_routes_reach_home() {
        assert_eq!(Page::entry(route::UPDATE_STATUS), Page::UpdateStatus);
        assert_eq!(Page::entry(route::UPDATE_HISTORY), Page::UpdateHistory);
        for n in 0..=route::LAST_ROUTE {
            let page = Page::entry(n);
            if n <= HOME {
                assert_eq!(page.tab(), n);
            }
            let mut cur = page;
            for _ in 0..4 {
                if let Some(p) = cur.parent() {
                    cur = p;
                }
            }
            assert_eq!(cur, Page::Home);
        }
        assert_eq!(Page::entry(99), Page::Category(7));
    }
    #[test]
    fn localized_page_search_reaches_nested_destinations() {
        for (key, page) in [
            ("系统信息", Page::About),
            ("任务管理器", Page::Integration),
            ("打开方式", Page::Defaults),
            ("Win+I", Page::ShellTools),
            ("显示与声音", Page::Category(1)),
            ("ipV6", Page::Connections),
            ("网关", Page::Connections),
            ("DNS", Page::Connections),
            ("存储 空间", Page::Storage),
            ("硬盘", Page::Storage),
            ("自启", Page::Startup),
            ("右键菜单", Page::Menu),
            ("网络属性", Page::Connections),
            ("麦克风", Page::Input),
        ] {
            assert!(
                search_links(key)
                    .iter()
                    .any(|r| r.action() == Some(Action::Visit(page.clone()))),
                "{key}"
            );
        }
        assert!(search_links("  ").is_empty());
        assert!(search_links("zzzz无匹配").is_empty());
    }
    #[test]
    fn nested_device_routes_survive_duplicates() {
        let d = Data {
            details: vec![
                Control::info("about/cpu", "处理器", "示例"),
                Control::info("device/if/13", "网络A", "已连接"),
                Control::info("device/if/13/address0", "IPv4 地址", "192.0.2.1/24"),
                Control::info("device/if/42", "网络B", "已连接"),
                Control::info("device/if/42/address0", "IPv4 地址", "192.0.2.2/24"),
                Control::info("device/disk/D", "本地磁盘 (D:)", "驱动器"),
                Control::info("device/disk/D/fs", "文件系统", "NTFS"),
            ],
            ..Default::default()
        };
        let rows = catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        for (query, page, parent) in [
            ("网络A IPv4", Page::Adapter("13".into()), Page::Connections),
            ("网络B IPv4", Page::Adapter("42".into()), Page::Connections),
            ("D: NTFS", Page::Disk("D".into()), Page::Storage),
        ] {
            let ids = filtered(&rows, HOME, query);
            assert_eq!(ids.len(), 1);
            assert_eq!(rows[ids[0]].page, page);
            assert_eq!(page.parent(), Some(parent.clone()));
            assert!(
                rows.iter()
                    .any(|r| r.page == parent && r.action() == Some(Action::Visit(page.clone())))
            );
        }
        assert_eq!(rows[filtered(&rows, HOME, "cpu 示例")[0]].page, Page::About);
    }
    #[test]
    fn every_setting_is_reachable() {
        let mut d = Data::default();
        for id in [
            "audio/out/level",
            "audio/in/mute",
            "mixer/test",
            "display/1/0/brightness",
            "display/1/0/contrast",
            "device/disk/C",
            "device/if/123",
            "input/repeat",
            "input/drag",
            "input/snap",
            "power/screen",
        ] {
            let c = Control::adjust(id, "示例", "单测", Ok(0), 100, 2);
            if id.starts_with("display/") {
                d.displays.push(c);
            } else if id.starts_with("device/") {
                d.devices.push(c);
            } else if id.starts_with("input/") {
                d.inputs.push(c);
            } else if id.starts_with("power/") {
                d.power.push(c);
            } else {
                d.media.push(c);
            }
        }
        d.installed.push(sys_backend::InstalledAppEntry {
            name: "测试".into(),
            version: "3".into(),
            publisher: "示例".into(),
            uninstall_cmd: "fixture".into(),
            ..Default::default()
        });
        assert_eq!(links(&Page::Displays, &d).len(), 1);
        assert_eq!(links(&Page::Category(4),&d)[0].action(),Some(Action::FolderOptions));
        for r in catalog(&d, &ShellConfig::default(), &FilesPrefs::default()) {
            assert_eq!(r.page.tab(), r.tab);
            assert!(!matches!(r.page, Page::Home | Page::Category(_)));
            let mut page = r.page;
            while let Some(parent) = page.parent() {
                if parent == Page::Home {
                    break;
                }
                let rows = links(&parent, &d);
                assert!(
                    rows.iter()
                        .any(|r| r.action() == Some(Action::Visit(page.clone()))),
                    "{page:?}"
                );
                page = parent;
            }
        }
    }
    #[test]
    fn device_shortcuts_retain_canonical_search_routes(){
        let rows=links(&Page::Category(6),&Data::default());
        for dest in [Page::Output,Page::Input,Page::Displays]{
            assert!(rows.iter().any(|r|r.action()==Some(Action::Visit(dest.clone()))));
            assert!(device_path(&dest,Some(&Page::Category(6))));
            assert!(!device_path(&dest,None));
        }
        assert_eq!(Page::entry(route::PRINTERS).parent(),Some(Page::Category(6)));
        assert_eq!(Page::entry(route::ABOUT).parent(),Some(Page::Category(1)));
    }
    #[test]
    fn side_navigation_follows_legacy_and_new_destinations() {
        let data = Data::default();
        for tab in NAV.into_iter().skip(1) {
            let page = Page::entry(tab);
            let children = links(&page, &data);
            assert!(!children.is_empty(), "{page:?}");
            for child in children {
                if let Some(Action::External(i))=child.action(){
                    assert_eq!(tab,6);
                    assert_eq!(targets::SYSTEM_TARGETS[i].category,"蓝牙和其他设备");
                    assert!(child.detail.starts_with("Windows"));
                    continue;
                }
                let Some(Action::Visit(dest)) = child.action() else {
                    panic!()
                };
                if device_path(&dest,Some(&page)){
                    assert_eq!(tab,6);
                    assert_eq!(dest.section(),1);
                    assert!(!device_path(&dest,Some(&Page::Sound)));
                    continue;
                }
                assert_eq!(dest.section(), tab);
                assert_eq!(dest.parent().as_ref(), Some(&page));
            }
        }
        for (id, section) in [
            (route::SLEEP, 1),
            (route::FILES, 3),
            (route::MENU, 3),
            (route::BLUETOOTH, 6),
            (route::TAKEOVER, 3),
            (route::WIFI, 7),
        ] {
            assert_eq!(Page::entry(id).section(), section);
        }
        for (query, section) in [
            ("窗口排列", 1),
            ("更新历史", UPDATE),
            ("贴靠", 1),
            ("游戏模式", GAMING),
            ("粘滞键", ACCESS),
            ("时区", TIME),
            ("右键菜单", 3),
        ] {
            let Some(Action::Visit(dest)) = search_links(query)[0].action() else {
                panic!()
            };
            assert_eq!(dest.section(), section);
        }
    }
    #[test]
    fn search_matches_target_pages() {
        let d = Data::default();
        let rows = catalog(&d, &ShellConfig::default(), &FilesPrefs::default());
        let ids = filtered(&rows, HOME, "显示隐藏文件");
        assert_eq!(ids.len(), 1);
        assert_eq!(rows[ids[0]].page, Page::Visibility);
        assert_eq!(
            search_links(" 声音 ")[0].action(),
            Some(Action::Visit(Page::Sound))
        );
        assert!(search_links("显示隐藏文件").is_empty());
        let home = links(&Page::Home, &d);
        assert_eq!(home.len(), 22);
        let desktop = Some(Action::Visit(Page::DesktopMode));
        assert_eq!(home.iter().filter(|r| r.action() == desktop).count(), 1);
        assert!(search_links("完全接管").iter().any(|r| r.action() == desktop));
        assert_eq!(Page::entry(route::DESKTOP_MODE).parent(),Some(Page::Integration));
        assert_eq!(home.iter().filter(|r| r.action() == Some(Action::Visit(Page::Integration))).count(), 1);
        assert_eq!(home[0].action(), Some(Action::Visit(Page::Wifi)));
        assert_eq!(Page::entry(route::SAVED_WIFI).parent(),Some(Page::Wifi));
        for target in [Page::Sound, Page::Wifi, Page::Bluetooth] {
            assert!(
                home.iter()
                    .any(|r| r.action() == Some(Action::Visit(target.clone())))
            );
        }
        let system = links(&Page::Category(1), &d);
        assert_eq!(
            system.iter().filter_map(Row::action).collect::<Vec<_>>(),
            [
                Page::Sound,
                Page::Displays,
                Page::Category(0),
                Page::Storage,
                Page::Multitasking,
                Page::Clipboard,
                Page::About
            ]
            .map(Action::Visit)
        );
        assert_eq!(links(&Page::Sound, &d).len(), 3);
    }
}
