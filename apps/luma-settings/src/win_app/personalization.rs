use super::*;
use windows::{
    Win32::{
        Graphics::{
            Dwm::DwmGetColorizationColor,
            Gdi::{COLOR_BACKGROUND, GetSysColor},
        },
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, PCWSTR},
};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub(in super::super) enum PersonalPage {
    Background,
    Colors,
    Themes,
    MouseCursors,
    DynamicLighting,
    LockScreen,
    TextInput,
    Start,
    Taskbar,
    Fonts,
    DeviceUsage,
    PointerStyle,
    TextCursor,
    SoundScheme,
    DesktopIcons,
    ScreenSaver,
    ContrastThemes,
    ColorFilters,
}

impl PersonalPage {
    pub(super) const ROOT: [Self; 11] = [
        Self::Background,
        Self::Colors,
        Self::Themes,
        Self::MouseCursors,
        Self::DynamicLighting,
        Self::LockScreen,
        Self::TextInput,
        Self::Start,
        Self::Taskbar,
        Self::Fonts,
        Self::DeviceUsage,
    ];
    pub(super) const ALL: [Self; 18] = [
        Self::Background,
        Self::Colors,
        Self::Themes,
        Self::MouseCursors,
        Self::DynamicLighting,
        Self::LockScreen,
        Self::TextInput,
        Self::Start,
        Self::Taskbar,
        Self::Fonts,
        Self::DeviceUsage,
        Self::PointerStyle,
        Self::TextCursor,
        Self::SoundScheme,
        Self::DesktopIcons,
        Self::ScreenSaver,
        Self::ContrastThemes,
        Self::ColorFilters,
    ];

    pub(in super::super) fn target(self) -> NativeTarget {
        use PersonalPage::*;
        match self {
            Background => NativeTarget::Background,
            Colors => NativeTarget::Colors,
            Themes => NativeTarget::Themes,
            MouseCursors => NativeTarget::MouseCursors,
            DynamicLighting => NativeTarget::DynamicLighting,
            LockScreen => NativeTarget::LockScreen,
            TextInput => NativeTarget::TextInput,
            Start => NativeTarget::Start,
            Taskbar => NativeTarget::Taskbar,
            Fonts => NativeTarget::Fonts,
            DeviceUsage => NativeTarget::DeviceUsage,
            PointerStyle => NativeTarget::PointerStyle,
            TextCursor => NativeTarget::TextCursor,
            SoundScheme => NativeTarget::SoundScheme,
            DesktopIcons => NativeTarget::DesktopIcons,
            ScreenSaver => NativeTarget::ScreenSaver,
            ContrastThemes => NativeTarget::ContrastThemes,
            ColorFilters => NativeTarget::ColorFilters,
        }
    }

    pub(super) fn parent(self) -> Page {
        use PersonalPage::*;
        match self {
            PointerStyle | TextCursor => Page::Personalize(MouseCursors),
            SoundScheme | DesktopIcons => Page::Personalize(Themes),
            ScreenSaver => Page::Personalize(LockScreen),
            ContrastThemes | ColorFilters => Page::Personalize(Colors),
            _ => Page::Category(3),
        }
    }

    pub(super) fn title(self) -> &'static str {
        use PersonalPage::*;
        match self {
            Background => "背景",
            Colors => "颜色",
            Themes => "主题",
            MouseCursors => "鼠标指针与光标",
            DynamicLighting => "动态光效",
            LockScreen => "锁屏界面",
            TextInput => "文本输入",
            Start => "开始",
            Taskbar => "任务栏",
            Fonts => "字体",
            DeviceUsage => "设备使用情况",
            PointerStyle => "指针颜色和大小",
            TextCursor => "文本光标",
            SoundScheme => "声音方案",
            DesktopIcons => "桌面图标设置",
            ScreenSaver => "屏幕保护程序",
            ContrastThemes => "对比度主题",
            ColorFilters => "颜色滤镜",
        }
    }
    pub(super) fn alias(self) -> &'static str {
        use PersonalPage::*;
        match self {
            Background => "桌面壁纸 桌面 图片 纯色 幻灯片 wallpaper",
            Colors => "配色 主题色 强调色 自定义颜色 深色模式 浅色模式 透明效果 accent",
            Themes => "Windows 主题 桌面 声音方案 themes",
            MouseCursors => {
                "鼠标光标 光标方案 指针方案 指针阴影 轨迹 指针尾部 Ctrl 定位 皮肤 cursor"
            }
            DynamicLighting => "动态照明 灯光 亮度 键盘 RGB",
            LockScreen => "锁定屏幕 锁屏壁纸 登录背景 聚焦",
            TextInput => "输入法 触摸键盘 语音输入 候选窗口 表情符号",
            Start => "开始菜单 最近添加的应用 最近打开的项目 建议 文件夹",
            Taskbar => "任务栏位置 图标对齐 自动隐藏 合并按钮 系统托盘 徽章 多显示器 taskbar",
            Fonts => "字形 安装字体 字体预览 font",
            DeviceUsage => "设备用途 开发 游戏 娱乐 学校 商务 创造力",
            PointerStyle => "光标颜色 光标大小 指针样式 鼠标指针与触控 触控指示器",
            TextCursor => "插入光标 光标宽度 光标颜色 文本光标粗细 指示器 光标闪烁",
            SoundScheme => "系统声音 声音主题 提示音 启动声音 音效",
            DesktopIcons => "桌面图标 此电脑 回收站 计算机 网络 控制面板",
            ScreenSaver => "屏保 等待时间 恢复时显示登录屏幕",
            ContrastThemes => "高对比度 对比主题",
            ColorFilters => "颜色筛选器 色盲 灰度 反色",
        }
    }
    pub(super) fn icon(self) -> LumaIcon {
        use LumaIcon as I;
        use PersonalPage::*;
        match self {
            Background | ScreenSaver => I::Wallpaper,
            Colors | ColorFilters => I::ColorWheel,
            DynamicLighting => I::SparkleLight,
            Themes | ContrastThemes => I::PreviewPane,
            MouseCursors | PointerStyle => I::MouseArrow,
            TextCursor | TextInput | Fonts => I::Rename,
            LockScreen => I::ScreenLock,
            Taskbar | DesktopIcons => I::ShowDesktop,
            Start => I::ViewGrid,
            SoundScheme => I::Volume,
            DeviceUsage => I::ThisPc,
        }
    }

    fn hint(self) -> &'static str {
        use PersonalPage::*;
        match self {
            Background => "图片、纯色、幻灯片和桌面壁纸",
            Colors => "深浅模式、透明效果和 Windows 主题色",
            Themes => "桌面背景、主题色、系统声音、指针和桌面图标",
            MouseCursors => "指针方案、阴影、轨迹和文本光标",
            DynamicLighting => "兼容设备的灯光、亮度、效果和应用优先级",
            LockScreen => "Windows 聚焦、锁屏图片、状态和屏保",
            TextInput => "触摸键盘、候选窗口、语音输入和表情面板",
            Start => "最近使用的应用和项目、建议与文件夹",
            Taskbar => "位置、图标对齐、自动隐藏和系统托盘",
            Fonts => "已安装字体、预览、筛选和安装",
            DeviceUsage => "开发、游戏、创作、学习、娱乐和商务偏好",
            PointerStyle => "指针样式、颜色、尺寸和触控指示器",
            TextCursor => "指示器颜色、大小、闪烁速率和光标粗细",
            SoundScheme => "事件提示音和 Windows 启动声音",
            DesktopIcons => "选择此电脑、回收站、网络和控制面板图标",
            ScreenSaver => "选择屏保、等待时间和恢复时的登录选项",
            ContrastThemes => "高对比度配色、快捷键和通知",
            ColorFilters => "色觉辅助、灰度和反色",
        }
    }

    pub(super) fn owner(id: &str) -> Self {
        match id {
            "appearance/shadow" | "appearance/trails" => Self::MouseCursors,
            "appearance/timeout" => Self::ScreenSaver,
            _ => Self::Themes,
        }
    }
    pub(super) fn shares(self, row: &Row) -> bool {
        use PersonalPage::*;
        match self {
            MouseCursors => {
                matches!(&row.widget,Widget::Toggle(_,Action::Change(id,..)) if matches!(id.as_str(),"input/sonar"|"input/vanish"))
            }
            TextCursor => matches!(&row.widget,Widget::Range(c) if c.id=="input/caret"),
            Colors => {
                matches!(row.page, Page::Theme)
                    && matches!(row.widget,Widget::Choices(_,ref values) if values.iter().any(|(_,a)|matches!(a,Action::Set(_, "theme_mode",_))))
            }
            DesktopIcons => matches!(
                row.widget,
                Widget::Toggle(_, Action::Set(_, "show_desktop_icons", _))
            ),
            _ => false,
        }
    }

    pub(super) fn summary(self, data: &Data) -> String {
        let item = match self {
            Self::MouseCursors => "scheme",
            Self::Colors => "palette",
            Self::Background => "desktop",
            Self::Themes => "theme",
            Self::SoundScheme => "sounds",
            Self::PointerStyle => "pointer",
            Self::Taskbar => "taskbar",
            Self::DeviceUsage => "usage",
            Self::ScreenSaver => "screensaver",
            _ => return self.hint().into(),
        };
        data.appearance
            .iter()
            .find(|x| x.id.strip_prefix("appearance/info/") == Some(item))
            .map_or_else(|| self.hint().to_owned(), |x| x.detail.clone())
    }
    pub(super) fn rows(self, data: &Data) -> Vec<Row> {
        use LumaIcon as I;
        use PersonalPage::*;
        let mut result = Vec::new();
        let mut push = |title: &str, hint: &str, widget| {
            let mut row = Row::new(3, title, hint, widget).at(Page::Personalize(self));
            row.id = 100_000_000 + result.len() as u32;
            result.push(row);
        };
        let native = |target| Widget::Button("管理", Action::SystemUi(SystemUi::Native(target)));
        let mut group: &[Self] = &[];
        let mut related: &[(Page, I, &str)] = &[];
        match self {
            Background => {
                group = &[Colors, Themes, DesktopIcons, LockScreen];
                related = &[(Page::Displays, I::Monitor, "显示器和屏幕亮度")];
            }
            Colors => {
                group = &[ContrastThemes, ColorFilters, PointerStyle];
                related = &[(Page::Effects, I::PreviewPane, "Windows 动画和窗口效果")];
            }
            Themes => {
                group = &[
                    Background,
                    Colors,
                    SoundScheme,
                    MouseCursors,
                    DesktopIcons,
                    ContrastThemes,
                ];
                related = &[(Page::Theme, I::Settings, "单独设置 Luma 的主题和动效")];
            }
            MouseCursors => {
                group = &[PointerStyle, TextCursor];
                related = &[(
                    Page::Pointer,
                    I::ControlCenter,
                    "指针速度、滚轮和默认按钮定位",
                )];
            }
            PointerStyle => {
                group = &[TextCursor, ContrastThemes];
                related = &[(Page::Pointer, I::ControlCenter, "速度、滚动和定位")];
            }
            TextCursor => {
                group = &[PointerStyle, TextInput];
                related = &[(Page::Keyboard, I::Rename, "重复速度、延迟与快捷键")];
            }
            LockScreen => {
                group = &[ScreenSaver, Background];
                related = &[(Page::Sleep, I::FocusMoon, "屏幕关闭和睡眠时间")];
            }
            ScreenSaver => {
                related = &[
                    (Page::Sleep, I::FocusMoon, "屏幕关闭和睡眠时间"),
                    (Page::Plans, I::Battery, "电源计划和闲置设置"),
                ];
            }
            SoundScheme => {
                related = &[
                    (Page::Sound, I::Volume, "扬声器和麦克风音量"),
                    (Page::Mixer, I::ControlCenter, "各个应用的声音和静音"),
                ];
            }
            DesktopIcons => {
                related = &[(
                    Page::Visibility,
                    I::Folder,
                    "隐藏项目、系统文件和文件扩展名",
                )];
            }
            DynamicLighting => {
                group = &[Colors];
                related = &[
                    (Page::Keyboard, I::Rename, "键盘和快捷操作"),
                    (Page::Pointer, I::ControlCenter, "鼠标速度和滚动"),
                ];
            }
            TextInput => {
                group = &[TextCursor, Fonts];
                related = &[
                    (Page::Keyboard, I::Rename, "键盘和快捷操作"),
                    (Page::Language, I::ControlCenter, "语言、区域和格式"),
                ];
            }
            Start => {
                group = &[Taskbar, Colors];
                related = &[
                    (Page::ShellTools, I::Settings, "Luma 启动器和快捷键"),
                    (Page::Installed, I::ViewGrid, "管理本机安装的应用"),
                ];
            }
            Taskbar => {
                group = &[Colors, Start];
                related = &[
                    (Page::Bar, I::ShowDesktop, "设置 Luma 状态栏位置和 Dock 样式"),
                    (
                        Page::Stats,
                        I::ControlCenter,
                        "状态栏的处理器、内存和网络速率",
                    ),
                    (Page::Clock, I::FocusMoon, "日期和时区"),
                ];
            }
            Fonts => {
                push(
                    "安装与预览字体",
                    "拖放安装、按语言筛选和查看字形",
                    native(NativeTarget::FontSettings),
                );
                group = &[TextInput];
                related = &[(Page::Language, I::Rename, "语言和区域格式")];
            }
            DeviceUsage => {
                related = &[
                    (Page::GameMode, I::ControlCenter, "游戏模式与控制器"),
                    (Page::Permissions, I::Settings, "本地隐私与权限设置"),
                ];
            }
            ContrastThemes => {
                group = &[ColorFilters, PointerStyle];
                related = &[(Page::Effects, I::PreviewPane, "Windows 动画和窗口效果")];
            }
            ColorFilters => {
                group = &[ContrastThemes, PointerStyle];
            }
        }
        if self != Fonts {
            let title = match self {
                Background => "桌面壁纸和背景色",
                Colors => "Windows 配色",
                Themes => "当前主题",
                MouseCursors => "指针方案",
                PointerStyle => "指针样式与尺寸",
                TextCursor => "文本光标指示器",
                ScreenSaver => "选择屏幕保护程序",
                SoundScheme => "系统事件声音",
                DeviceUsage => "设备用途偏好",
                Taskbar => "Windows 任务栏",
                Start => "开始菜单选项",
                DynamicLighting => "设备灯光和亮度",
                LockScreen => "锁屏背景与状态",
                TextInput => "输入面板主题",
                DesktopIcons => "Windows 桌面图标",
                ContrastThemes => "高对比度配色",
                ColorFilters => "色觉辅助与灰度",
                Fonts => unreachable!(),
            };
            push(title, &self.summary(data), native(self.target()));
        }
        if self == Colors {
            for item in &data.appearance {
                if matches!(
                    item.id.as_str(),
                    "appearance/info/accent" | "appearance/info/transparency"
                ) {
                    push(&item.title, &item.detail, Widget::Info);
                }
            }
        }
        for &key in group {
            push(
                key.title(),
                &key.summary(data),
                Widget::Link(key.icon(), Action::Visit(Page::Personalize(key))),
            );
        }
        for (page, icon, hint) in related {
            push(
                page.title(),
                hint,
                Widget::Link(*icon, Action::Visit(page.clone())),
            );
        }
        result
    }
}

#[derive(Debug, Clone, Copy)]
struct Setting {
    id: &'static str,
    title: &'static str,
    detail: &'static str,
    get: SYSTEM_PARAMETERS_INFO_ACTION,
    set: SYSTEM_PARAMETERS_INFO_ACTION,
    min: i32,
    max: i32,
}
const SETTINGS: [Setting; 3] = [
    Setting {
        id: "appearance/shadow",
        title: "指针阴影",
        detail: "在鼠标指针下方显示阴影",
        get: SPI_GETCURSORSHADOW,
        set: SPI_SETCURSORSHADOW,
        min: 0,
        max: 1,
    },
    Setting {
        id: "appearance/trails",
        title: "鼠标指针轨迹",
        detail: "0 为关闭，数值越大轨迹越长",
        get: SPI_GETMOUSETRAILS,
        set: SPI_SETMOUSETRAILS,
        min: 0,
        max: 6,
    },
    Setting {
        id: "appearance/timeout",
        title: "屏保等待时间（分钟）",
        detail: "选择屏幕保护程序并启用后生效",
        get: SPI_GETSCREENSAVETIMEOUT,
        set: SPI_SETSCREENSAVETIMEOUT,
        min: 1,
        max: 60,
    },
];

fn system_read(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Result<i32, String> {
    let mut raw = 0i32;
    unsafe {
        SystemParametersInfoW(
            action,
            0,
            Some((&raw mut raw).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(|e| format!("无法读取系统选项 · {e}"))?;
    Ok(raw)
}

impl Setting {
    fn decode(self, raw: i32) -> Result<i32, String> {
        let value = match self.id {
            "appearance/trails" if raw >= 0 => raw.saturating_sub(1).max(0),
            "appearance/timeout" if raw % 60 == 0 => raw / 60,
            "appearance/timeout" => return Err(format!("当前为 {raw} 秒，请在屏幕保护程序中调整")),
            _ => raw,
        };
        if !(self.min..=self.max).contains(&value) {
            return Err("当前值超出可调范围，请在系统面板中调整".into());
        }
        Ok(value)
    }
    fn encoded(self, v: i32) -> Result<(u32, usize), String> {
        if !(self.min..=self.max).contains(&v) {
            return Err("超出可调范围".into());
        }
        Ok(match self.id {
            "appearance/shadow" => (0, v as usize),
            "appearance/trails" => (if v == 0 { 0 } else { v as u32 + 1 }, 0),
            "appearance/timeout" => (v as u32 * 60, 0),
            _ => return Err("无法识别该外观选项".into()),
        })
    }
    fn read(self) -> Result<i32, String> {
        self.decode(system_read(self.get)?)
    }
}
pub(in super::super) fn appearance_write(id: &str, v: i32) -> Result<i32, String> {
    let setting = SETTINGS
        .iter()
        .find(|s| s.id == id)
        .ok_or("该选项由 Windows 管理")?;
    let (u, p) = setting.encoded(v)?;
    if setting.read()? != v {
        unsafe {
            SystemParametersInfoW(
                setting.set,
                u,
                Some(p as *mut _),
                SPIF_SENDCHANGE | SPIF_UPDATEINIFILE,
            )
        }
        .map_err(|e| format!("系统未接受修改 · {e}"))?;
    }
    setting.read()
}

fn number(path: &str, key: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut len = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            &HSTRING::from(key),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
    };
    (status.is_ok() && len == 4).then_some(value)
}
fn string(path: &str, key: &str) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut len = std::mem::size_of_val(&buf) as u32;
    let key = HSTRING::from(key);
    let name = if key.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(key.as_ptr())
    };
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .ok()
    .ok()?;
    let end = buf.iter().position(|&ch| ch == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}
fn light(n: u32) -> Option<&'static str> {
    match n {
        0 => Some("深色"),
        1 => Some("浅色"),
        _ => None,
    }
}
fn rgb(color: u32) -> String {
    format!("#{:06X}", color & 0xffffff)
}
fn colorref_rgb(value: u32) -> String {
    let [red, green, blue, _] = value.to_le_bytes();
    rgb(u32::from_be_bytes([0, red, green, blue]))
}
fn filename(value: &str) -> Option<&str> {
    std::path::Path::new(value)
        .file_name()?
        .to_str()
        .filter(|s| !s.trim().is_empty())
}
pub(in super::super) fn appearance_snapshot() -> Vec<Control> {
    let mut rows = Vec::new();
    for s in SETTINGS {
        let mut item = Control::adjust(s.id, s.title, s.detail, s.read(), s.max, 1);
        item.min = s.min;
        rows.push(item);
    }
    let mut record = |key: &str, title: &str, detail: &str| {
        rows.push(Control::info(
            &format!("appearance/info/{key}"),
            title,
            detail,
        ));
    };
    const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes";
    const MODES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const CURSOR: &str = r"Software\Microsoft\Accessibility";
    const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    if let Some(path) = string(THEME, "CurrentTheme")
        && let Some(name) = filename(&path)
    {
        let label = name.strip_suffix(".theme").unwrap_or(name);
        record(
            "theme",
            "当前主题",
            &format!("{label}  ·  背景、颜色、声音和指针"),
        );
    }
    if let Some(system) = number(MODES, "SystemUsesLightTheme").and_then(light)
        && let Some(app) = number(MODES, "AppsUseLightTheme").and_then(light)
    {
        record(
            "palette",
            "Windows 配色",
            &format!("系统{system}  ·  应用{app}"),
        );
    }
    if let Some(t @ 0..=1) = number(MODES, "EnableTransparency") {
        record(
            "transparency",
            "透明效果",
            if t == 1 { "已开启" } else { "已关闭" },
        );
    }
    let mut color = 0u32;
    if unsafe { DwmGetColorizationColor(&mut color, &mut Default::default()) }.is_ok() {
        record("accent", "窗口主题色", &rgb(color));
    }
    let mut wallpaper = [0u16; 1024];
    if unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            wallpaper.len() as u32,
            Some(wallpaper.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
    {
        let path = String::from_utf16_lossy(
            &wallpaper[..wallpaper
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(wallpaper.len())],
        );
        let background = colorref_rgb(unsafe { GetSysColor(COLOR_BACKGROUND) });
        let desc = filename(&path).map_or_else(
            || format!("桌面背景色  {background}"),
            |name| format!("{name}  ·  背景色 {background}"),
        );
        record("desktop", "桌面背景", &desc);
    }
    if let Some(name) = string(r"Control Panel\Cursors", "") {
        record("scheme", "指针方案", &format!("{name}  ·  指针方案和效果"));
    }
    if let Some(size @ 1..=15) = number(CURSOR, "CursorSize") {
        record(
            "pointer",
            "指针大小",
            &format!("大小 {size}  ·  样式、颜色和触控指示器"),
        );
    }
    if let Some(id) = string(r"AppEvents\Schemes", "") {
        let name = match id.as_str() {
            ".Default" => Some("Windows 默认".to_string()),
            ".None" => Some("无声".to_string()),
            _ => string(&format!(r"AppEvents\Schemes\Names\{id}"), "")
                .filter(|s| !s.starts_with('@')),
        };
        if let Some(name) = name {
            record("sounds", "声音方案", &name);
        }
    }
    if let Ok(active) = system_read(SPI_GETSCREENSAVEACTIVE) {
        let label = if active == 0 {
            "已关闭"
        } else {
            "已启用"
        };
        record(
            "screensaver",
            "屏幕保护程序",
            &format!("{label}  ·  选择屏保与恢复登录选项"),
        );
    }
    if let Some(alignment @ 0..=1) = number(ADVANCED, "TaskbarAl") {
        let align = if alignment == 1 { "居中" } else { "靠左" };
        record(
            "taskbar",
            "任务栏图标",
            &format!("图标{align}  ·  位置、行为和托盘"),
        );
    }
    let mut choices = Vec::new();
    for (key, label) in [
        ("developer", "开发"),
        ("gaming", "游戏"),
        ("creative", "创作"),
        ("schoolwork", "学校"),
        ("entertainment", "娱乐"),
        ("business", "商务"),
        ("family", "家庭"),
    ] {
        if number(
            &format!(r"Software\Microsoft\Windows\CurrentVersion\CloudExperienceHost\Intent\{key}"),
            "Intent",
        ) == Some(1)
        {
            choices.push(label);
        }
    }
    if !choices.is_empty() {
        record("usage", "使用偏好", &choices.join("、"));
    }
    rows
}
pub(in super::super) fn appearance_rows(items: &[Control]) -> Vec<Row> {
    items
        .iter()
        .filter(|c| SETTINGS.iter().any(|s| s.id == c.id))
        .map(|c| Row::control(3, c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjustment_arguments_round_trip_without_an_os_write() {
        for item in SETTINGS {
            for value in item.min..=item.max {
                let (u, p) = item.encoded(value).unwrap();
                assert_eq!(item.decode(u as i32 + p as i32), Ok(value));
            }
            assert!(item.encoded(item.min - 1).is_err());
            assert!(item.encoded(item.max + 1).is_err());
        }
        assert_eq!(SETTINGS[1].decode(1), Ok(0));
        assert!(SETTINGS[2].decode(75).is_err());
        assert!(appearance_write("appearance/info/palette", 1).is_err());
        assert_eq!(rgb(0xff123456), "#123456");
        assert_eq!(colorref_rgb(0x563412), "#123456");
    }

    #[test]
    fn cursor_shortcuts_keep_their_settings_and_target_pages() {
        let data = Data::default();
        for (from, to) in [
            (Page::Pointer, PersonalPage::MouseCursors),
            (Page::Keyboard, PersonalPage::TextCursor),
        ] {
            assert!(
                links(&from, &data)
                    .iter()
                    .any(|row| row.action() == Some(Action::Visit(Page::Personalize(to))))
            );
        }
        for (id, page, max) in [
            ("input/sonar", PersonalPage::MouseCursors, 1),
            ("input/vanish", PersonalPage::MouseCursors, 1),
            ("input/caret", PersonalPage::TextCursor, 20),
        ] {
            let row = Row::control(6, &Control::adjust(id, "测试", "", Ok(1), max, 1));
            assert!(page.shares(&row));
            assert!(!PersonalPage::Taskbar.shares(&row));
        }
    }

    #[test]
    fn each_page_has_a_parent_and_action() {
        let data = Data::default();
        for item in PersonalPage::ALL {
            let page = Page::Personalize(item);
            assert_eq!(page.section(), 3);
            assert!(
                links(&item.parent(), &data)
                    .iter()
                    .any(|r| r.action() == Some(Action::Visit(page.clone())))
            );
            let content = item.rows(&data);
            assert!(content.len() >= 2);
            assert!(
                content
                    .iter()
                    .any(|row| matches!(row.action(), Some(Action::SystemUi(_))))
            );
            assert!(
                search_links(item.title())
                    .iter()
                    .any(|row| row.action() == Some(Action::Visit(page.clone())))
            );
        }
        for key in [
            "屏保",
            "桌面壁纸",
            "光标颜色",
            "配色",
            "指针方案",
            "桌面图标",
            "任务栏位置",
        ] {
            assert!(
                search_links(key)
                    .iter()
                    .any(|row| matches!(row.action(), Some(Action::Visit(Page::Personalize(_))))),
                "{key}"
            );
        }
    }

    #[test]
    fn appearance_query_is_read_only_and_controls_have_dynamic_limits() {
        let snapshot = appearance_snapshot();
        let controls = appearance_rows(&snapshot);
        assert_eq!(controls.len(), 3);
        for row in controls {
            assert!(matches!(row.page, Page::Personalize(_)));
        }
        assert!(snapshot.iter().all(|c| c.id.starts_with("appearance/")));
    }
}
