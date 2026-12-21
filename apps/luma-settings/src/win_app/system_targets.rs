//! 只允许通过目录索引打开固定系统页面。
use windows::core::HSTRING;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Debug, Clone, Copy)]
pub struct SystemTarget {
    pub title: &'static str,
    pub category: &'static str,
    pub aliases: &'static str,
    pub note: &'static str,
    pub source: &'static str,
    route: Destination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Destination { Windows(&'static str), Panel(&'static str) }

const fn windows(category: &'static str, title: &'static str, aliases: &'static str, uri: &'static str, note: &'static str) -> SystemTarget {
    SystemTarget { title, category, aliases, source: "Windows 设置", note, route: Destination::Windows(uri) }
}

const fn classic(category: &'static str, title: &'static str, aliases: &'static str, name: &'static str) -> SystemTarget {
    SystemTarget { title, category, aliases, source: "控制面板", note: "部分系统版本会转到 Windows 设置", route: Destination::Panel(name) }
}

pub static SYSTEM_TARGETS: &[SystemTarget] = &[
    windows("总入口", "Windows 设置", "系统设置 settings Win I", "ms-settings:", ""),
    classic("总入口", "控制面板", "经典设置 Control Panel", ""),
    windows("系统", "显示", "屏幕 分辨率 亮度 缩放 多显示器 display monitor DPI", "ms-settings:display", ""),
    windows("系统", "高级显示", "刷新率 显示适配器 屏幕信息 Hz", "ms-settings:display-advanced", "Windows 11 可能打开显示主页"),
    windows("系统", "图形设置", "显卡 GPU 图形性能首选项 独显 集显", "ms-settings:display-advancedgraphics", "需要支持的显卡与驱动"),
    windows("系统", "默认图形设置", "硬件加速 GPU 调度 自动 HDR 窗口化游戏优化", "ms-settings:display-advancedgraphics-default", "选项取决于系统与显卡"),
    windows("系统", "夜间模式", "夜灯 色温 护眼 蓝光 night light", "ms-settings:nightlight", ""),
    windows("系统", "屏幕旋转", "自动旋转 方向 锁定", "ms-settings:screenrotation", "需要支持旋转的设备"),
    windows("系统", "声音", "音量 播放 录音 音频 扬声器 sound audio", "ms-settings:sound", ""),
    windows("系统", "音量混合器", "各应用音量 混音器 输入输出设备 mixer", "ms-settings:apps-volume", ""),
    windows("系统", "所有声音设备", "管理声音设备 禁用 音频端点 耳机", "ms-settings:sound-devices", "页面随系统版本变化"),
    windows("系统", "默认麦克风属性", "音频输入 录音 mic microphone", "ms-settings:sound-defaultinputproperties", "需要可用的输入设备"),
    windows("系统", "默认输出设备属性", "扬声器 音频输出 耳机 speaker", "ms-settings:sound-defaultoutputproperties", "需要可用的输出设备"),
    windows("系统", "通知和操作", "通知中心 消息 横幅 提醒", "ms-settings:notifications", ""),
    windows("系统", "专注助手", "免打扰 勿扰模式 专注时段 焦点辅助 focus", "ms-settings:quiethours", "部分系统归入通知"),
    windows("系统", "定时免打扰", "自动规则 指定时段 专注助手", "ms-settings:quietmomentsscheduled", "随专注助手版本变化"),
    windows("系统", "投屏时免打扰", "重复显示 演示 专注助手 自动规则", "ms-settings:quietmomentspresentation", "随专注助手版本变化"),
    windows("系统", "电源和睡眠", "屏幕关闭 待机 电源模式 电池 power sleep", "ms-settings:powersleep", ""),
    windows("系统", "节电模式", "省电 电量 电池 battery saver", "ms-settings:batterysaver", "需要电池"),
    windows("系统", "节电模式设置", "省电阈值 自动开启 电池", "ms-settings:batterysaver-settings", "需要电池"),
    windows("系统", "电池使用情况", "电量消耗 应用耗电 电源", "ms-settings:batterysaver-usagedetails", "需要电池"),
    windows("系统", "能源建议", "节能 能效 碳排放", "ms-settings:energyrecommendations", "Windows 11 22624 或更高版本"),
    windows("系统", "存储", "磁盘 空间 临时文件 容量 硬盘 storage", "ms-settings:storagesense", ""),
    windows("系统", "存储感知", "自动清理 回收站 临时文件", "ms-settings:storagepolicies", ""),
    windows("系统", "清理建议", "存储空间 大文件 未使用应用", "ms-settings:storagerecommendations", "仅限支持的系统版本"),
    windows("系统", "磁盘和卷", "硬盘 SSD 分区 驱动器 卷标", "ms-settings:disksandvolumes", "仅限支持的系统版本"),
    windows("系统", "新内容的保存位置", "默认保存 文件 文档 图片 驱动器", "ms-settings:savelocations", ""),
    windows("系统", "多任务处理", "贴靠窗口 对齐 窗口管理 虚拟桌面 Alt Tab Snap", "ms-settings:multitasking", ""),
    windows("系统", "剪贴板", "剪切板 复制 历史记录 云同步 Win V", "ms-settings:clipboard", ""),
    windows("系统", "投影到此电脑", "无线显示器 投屏 Miracast", "ms-settings:project", "需要相应可选功能和硬件"),
    windows("系统", "跨设备体验", "共享体验 附近共享 跨设备", "ms-settings:crossdevice", ""),
    windows("系统", "远程桌面", "RDP 远程连接 主机", "ms-settings:remotedesktop", "功能受系统版本与策略限制"),
    windows("系统", "平板模式", "触控 二合一", "ms-settings:tabletmode", "仅 Windows 10，Windows 11 已移除"),
    windows("系统", "关于本机", "系统信息 设备规格 处理器 内存 版本 设备名称 Windows 规格", "ms-settings:about", ""),
    windows("系统", "控制中心", "快捷操作 快速设置", "ms-settings:controlcenter", "仅限支持的系统版本"),
    windows("蓝牙和其他设备", "蓝牙", "耳机 鼠标 蓝牙与设备 Bluetooth BLE", "ms-settings:bluetooth", "设备功能取决于蓝牙适配器"),
    windows("蓝牙和其他设备", "已连接设备", "其他设备 设备列表 添加设备 打印机", "ms-settings:connecteddevices", ""),
    windows("蓝牙和其他设备", "打印机和扫描仪", "打印 打印队列 打印机首选项 printer scanner", "ms-settings:printers", ""),
    windows("蓝牙和其他设备", "摄像头", "相机 网络摄像机 图像设置 webcam", "ms-settings:camera", "相机设备页需 Windows 11"),
    windows("蓝牙和其他设备", "鼠标", "指针速度 滚轮 主鼠标键 mouse", "ms-settings:mousetouchpad", ""),
    windows("蓝牙和其他设备", "触摸板", "触控板 手势 灵敏度 touchpad", "ms-settings:devices-touchpad", "需要触摸板"),
    windows("蓝牙和其他设备", "触摸", "触屏 触控 手势", "ms-settings:devices-touch", "需要触摸屏"),
    windows("蓝牙和其他设备", "笔和 Windows Ink", "触控笔 手写笔 手写输入", "ms-settings:pen", "需要触控笔支持"),
    windows("蓝牙和其他设备", "笔快捷键", "手写笔 按钮 快捷方式", "ms-settings:pen-button", "需要兼容的笔"),
    windows("蓝牙和其他设备", "旋钮设备", "滚轮 Surface Dial", "ms-settings:wheel", "需要已配对的 Surface Dial"),
    windows("蓝牙和其他设备", "自动播放", "可移动驱动器 存储卡 插入设备 AutoPlay", "ms-settings:autoplay", ""),
    windows("蓝牙和其他设备", "USB 设备", "连接通知 Type C 充电", "ms-settings:usb", ""),
    windows("蓝牙和其他设备", "手机连接", "连接手机 电话 安卓 跨设备 Phone Link", "ms-settings:mobile-devices", "因系统版本和组件而异"),
    windows("蓝牙和其他设备", "设备附加设置", "厂商附加功能 extras", "ms-settings:extras", "需要已安装相应组件"),
    windows("网络和 Internet", "网络状态", "网络和 Internet 联网 连接 属性 network", "ms-settings:network-status", ""),
    windows("网络和 Internet", "高级网络设置", "网卡 网络适配器 网络连接", "ms-settings:network-advancedsettings", "仅限支持的系统版本"),
    windows("网络和 Internet", "无线网络", "Wi-Fi WLAN 无线局域网 热点", "ms-settings:network-wifi", "需要无线适配器"),
    windows("网络和 Internet", "管理已知网络", "Wi-Fi WLAN 保存的网络 无线连接", "ms-settings:network-wifisettings", "需要无线适配器"),
    windows("网络和 Internet", "以太网", "有线网络 网线 IP DNS Ethernet", "ms-settings:network-ethernet", ""),
    windows("网络和 Internet", "VPN", "虚拟专用网络 隧道 远程访问", "ms-settings:network-vpn", ""),
    windows("网络和 Internet", "代理", "代理服务器 自动配置脚本 PAC proxy", "ms-settings:network-proxy", ""),
    windows("网络和 Internet", "移动热点", "网络共享 Wi-Fi 热点", "ms-settings:network-mobilehotspot", "需要兼容的网络适配器"),
    windows("网络和 Internet", "飞行模式", "无线设备 航空模式 airplane", "ms-settings:network-airplanemode", ""),
    windows("网络和 Internet", "手机网络和 SIM 卡", "蜂窝网络 移动数据 eSIM 4G 5G", "ms-settings:network-cellular", "需要蜂窝网络设备"),
    windows("网络和 Internet", "拨号", "宽带连接 PPPoE 调制解调器", "ms-settings:network-dialup", ""),
    windows("网络和 Internet", "DirectAccess", "直接访问 企业远程连接", "ms-settings:network-directaccess", "需要启用 DirectAccess"),
    windows("网络和 Internet", "近距离通信", "NFC 感应 邻近设备", "ms-settings:proximity", "需要兼容硬件"),
    windows("个性化", "个性化", "外观 桌面 壁纸 主题 样式", "ms-settings:personalization", ""),
    windows("个性化", "桌面背景", "壁纸 幻灯片 图片 聚焦 wallpaper", "ms-settings:personalization-background", ""),
    windows("个性化", "颜色", "深色模式 浅色模式 透明效果 强调色 主题色 ms-settings:colors", "ms-settings:personalization-colors", ""),
    windows("个性化", "主题", "桌面图标 鼠标指针 声音方案 theme", "ms-settings:themes", ""),
    windows("个性化", "锁屏界面", "锁屏壁纸 屏幕保护程序 聚焦", "ms-settings:lockscreen", ""),
    windows("个性化", "开始菜单", "开始屏幕 推荐项目 固定应用 start", "ms-settings:personalization-start", ""),
    windows("个性化", "开始菜单文件夹", "电源按钮旁 快捷目录", "ms-settings:personalization-start-places", ""),
    windows("个性化", "任务栏", "托盘 系统图标 搜索 自动隐藏 taskbar", "ms-settings:taskbar", ""),
    windows("个性化", "字体", "字形 安装字体 文字 font", "ms-settings:fonts", ""),
    windows("个性化", "文本输入外观", "输入法主题 触摸键盘 表情 面板", "ms-settings:personalization-textinput", "仅限支持的系统版本"),
    windows("个性化", "触摸键盘", "虚拟键盘 样式 大小 主题", "ms-settings:personalization-touchkeyboard", "仅限支持的系统版本"),
    windows("个性化", "动态照明", "RGB 灯光 灯效", "ms-settings:personalization-lighting", "需要 Windows 11 和兼容设备"),
    windows("个性化", "Copilot 键", "键盘 专用键 自定义键", "ms-settings:personalization-textinput-copilot-hardwarekey", "需要支持该按键的系统和硬件"),
    windows("个性化", "设备使用情况", "设备用途 个性化建议", "ms-settings:deviceusage", "随 Windows 版本变化"),
    windows("应用", "已安装的应用", "应用和功能 软件列表 卸载程序 程序管理", "ms-settings:appsfeatures", ""),
    windows("应用", "默认应用", "文件关联 打开方式 协议 默认浏览器 浏览器", "ms-settings:defaultapps", ""),
    windows("应用", "网站应用", "网站关联 链接 打开网页", "ms-settings:appsforwebsites", ""),
    windows("应用", "可选功能", "Windows 功能 组件 扩展功能", "ms-settings:optionalfeatures", ""),
    windows("应用", "启动应用", "开机启动 自启动 登录启动 startup", "ms-settings:startupapps", ""),
    windows("应用", "视频播放", "流媒体 视频处理 电池优化", "ms-settings:videoplayback", ""),
    windows("应用", "离线地图", "地图存储 离线导航", "ms-settings:maps", "仅限提供离线地图的系统"),
    windows("帐户", "你的信息", "账户 账号 头像 本地帐户 Microsoft 帐户 profile", "ms-settings:yourinfo", ""),
    windows("帐户", "电子邮件和帐户", "邮箱 账户 账号 邮件 应用账户", "ms-settings:emailandaccounts", ""),
    windows("帐户", "登录选项", "Windows Hello PIN 密码 指纹 人脸 安全密钥", "ms-settings:signinoptions", ""),
    windows("帐户", "动态锁", "离开 自动锁定 蓝牙", "ms-settings:signinoptions-dynamiclock", ""),
    windows("帐户", "其他用户", "家庭成员 账号 账户 本地用户", "ms-settings:otherusers", ""),
    windows("帐户", "家庭组成员", "家庭安全 家长控制 Microsoft 家庭", "ms-settings:family-group", "依赖帐户和系统版本"),
    windows("帐户", "访问工作或学校", "组织 企业 域连接 工作帐户 学校账户", "ms-settings:workplace", ""),
    windows("帐户", "企业预配包", "工作 学校 配置包", "ms-settings:workplace-provisioning", "需要组织部署预配包"),
    windows("帐户", "展台模式", "分配的访问权限 kiosk", "ms-settings:assignedaccess", "功能受版本和组织策略限制"),
    windows("帐户", "同步你的设置", "Windows 备份 首选项 同步帐户", "ms-settings:sync", ""),
    windows("帐户", "备份设置", "文件备份 Windows 备份", "ms-settings:backup", "Windows 11 可能转到同步页"),
    windows("帐户", "Windows Anywhere", "跨设备账户", "ms-settings:windowsanywhere", "需要兼容设备"),
    classic("系统", "系统属性", "关于 系统信息 sysdm.cpl", "Microsoft.System"),
    classic("系统", "声音", "播放 录音 音频 mmsys.cpl", "Microsoft.Sound"),
    classic("系统", "电源选项", "睡眠 电源计划 powercfg.cpl", "Microsoft.PowerOptions"),
    classic("蓝牙和其他设备", "设备和打印机", "添加设备 蓝牙", "Microsoft.DevicesAndPrinters"),
    classic("蓝牙和其他设备", "键盘", "重复速度 光标闪烁", "Microsoft.Keyboard"),
    classic("蓝牙和其他设备", "鼠标", "指针 滚轮 main.cpl", "Microsoft.Mouse"),
    classic("网络和 Internet", "网络和共享中心", "网卡 以太网 WLAN", "Microsoft.NetworkAndSharingCenter"),
    classic("网络和 Internet", "Internet 选项", "代理 连接 inetcpl.cpl", "Microsoft.InternetOptions"),
    classic("个性化", "文件资源管理器选项", "文件夹 扩展名 隐藏文件", "Microsoft.FolderOptions"),
    classic("个性化", "字体", "字形", "Microsoft.Fonts"),
    classic("应用", "程序和功能", "卸载软件 appwiz.cpl", "Microsoft.ProgramsAndFeatures"),
    classic("帐户", "用户帐户", "账户 账号", "Microsoft.UserAccounts"),
    classic("时间和语言", "日期和时间", "时钟 时区 timedate.cpl", "Microsoft.DateAndTime"),
    classic("时间和语言", "区域", "语言 格式 intl.cpl", "Microsoft.RegionAndLanguage"),
    classic("辅助功能", "轻松使用设置中心", "无障碍辅助", "Microsoft.EaseOfAccessCenter"),
];

fn key(text: &str) -> String {
    text.chars().filter(|ch| ch.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn search_system_targets(query: &str) -> Vec<usize> {
    static KEYS: std::sync::OnceLock<Vec<[String; 4]>> = std::sync::OnceLock::new();
    let keys = KEYS.get_or_init(|| SYSTEM_TARGETS.iter().map(|entry| {
        let route = match entry.route { Destination::Windows(uri) | Destination::Panel(uri) => uri };
        [key(entry.title), key(route), key(entry.aliases), key(&format!("{} {}", entry.source, entry.category))]
    }).collect());
    if query.trim().is_empty() { return (0..SYSTEM_TARGETS.len()).collect(); }
    let words: Vec<_> = query.split_whitespace().map(key).filter(|s| !s.is_empty()).collect();
    if words.is_empty() { return Vec::new(); }
    let mut found: Vec<_> = keys.iter().enumerate().filter_map(|(index, fields)| {
        let mut score = 0;
        for word in &words {
            let field = fields.iter().position(|value| value.contains(word))?;
            score += 3 * field + if fields[field] == *word { 0 } else if fields[field].starts_with(word) { 1 } else { 2 };
        }
        Some((score, index))
    }).collect();
    found.sort_unstable();
    found.into_iter().map(|(_, id)| id).collect()
}

pub fn open_system_target(index: usize) -> bool {
    let Some(entry) = SYSTEM_TARGETS.get(index) else { return false; };
    let success = match entry.route {
        Destination::Windows(uri) => {
            let result = unsafe { ShellExecuteW(None, windows::core::w!("open"), &HSTRING::from(uri), None, None, SW_SHOWNORMAL) };
            result.0 as isize > 32
        }
        Destination::Panel(name) => {
            let mut path = [0u16; 1024];
            let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut path)) } as usize;
            if !(1..path.len()).contains(&n) { return false; }
            let dir = std::path::PathBuf::from(String::from_utf16_lossy(&path[..n]));
            let mut command = std::process::Command::new(dir.join("control.exe"));
            if !name.is_empty() { command.args(["/name", name]); }
            command.current_dir(dir).spawn().is_ok()
        }
    };
    if !success { eprintln!("luma-settings: {} 导航失败，目标编号 {index}", entry.source); }
    success
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_targets_are_static_unique_and_navigation_only() {
        let mut seen = std::collections::HashSet::new();
        for t in SYSTEM_TARGETS {
            assert!(seen.insert(t.route));
            match t.route {
                Destination::Windows(uri) => {
                    let id = uri.strip_prefix("ms-settings:").unwrap();
                    assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
                    assert!(!id.contains("launch") && !id.ends_with("-action"));
                }
                Destination::Panel(name) => assert!(name.is_empty() || name.strip_prefix("Microsoft.")
                    .is_some_and(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))),
            }
        }
        assert!(!open_system_target(usize::MAX));
    }

    #[test]
    fn system_targets_searches_aliases_and_routes() {
        assert_eq!(search_system_targets("").len(), SYSTEM_TARGETS.len());
        for (term, title) in [("wI-FI", "无线网络"), ("控制面板 鼠标", "鼠标"), ("Microsoft.PowerOptions", "电源选项"), ("ms-settings:network-proxy", "代理")] {
            assert_eq!(SYSTEM_TARGETS[search_system_targets(term)[0]].title, title);
        }
        assert!(search_system_targets("cmd.exe /c example").is_empty());
    }
}
