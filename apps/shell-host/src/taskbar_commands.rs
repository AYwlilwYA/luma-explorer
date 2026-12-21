use shell_protocol::{TrayItemWire, settings_page as page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Primary,
    Page(usize),
    System(&'static str),
    Files,
    Radio,
    Mute,
    Input,
    ImeMode,
    TaskManager,
    Detail,
    Seconds,
    Clear,
    Edit,
    DesktopIcons,
    Refresh,
}

#[derive(Default)]
pub struct State {
    pub wifi: bool,
    pub bluetooth: bool,
    pub muted: bool,
    pub mic_muted: bool,
    pub detail: bool,
    pub seconds: bool,
    pub desktop_icons: bool,
}

// 菜单高度、键盘选择与鼠标执行共用同一行定义。
pub fn rows(id: &str, state: State) -> Vec<(&'static str, Action)> {
    use Action::*;
    let dock = ("\x1f状态栏与 Dock 设置", Page(page::DOCK));
    let notify = ("通知设置", System("ms-settings:notifications"));
    let task = ("任务管理器", TaskManager);
    match id {
        "clock" => vec![
            ("调整日期和时间", System("ms-settings:dateandtime")),
            ("日历与时钟", Primary),
            (
                if state.seconds {
                    "隐藏秒数"
                } else {
                    "显示秒数"
                },
                Seconds,
            ),
            ("时间和语言", Page(page::TIME)),
            notify,
            dock,
        ],
        "wifi" | "network_dual" | "network" => vec![
            ("查看可用网络", Primary),
            (
                if state.wifi {
                    "关闭 Wi-Fi"
                } else {
                    "开启 Wi-Fi"
                },
                Radio,
            ),
            ("Wi-Fi 设置", Page(page::WIFI)),
            ("网络和 Internet 设置", Page(page::NETWORK)),
            ("网络连接", System("ncpa.cpl")),
        ],
        "ethernet" => vec![
            ("以太网适配器", Primary),
            ("网络连接", System("ncpa.cpl")),
            ("网络和 Internet 设置", Page(page::NETWORK)),
        ],
        "bluetooth" => vec![
            ("查看蓝牙设备", Primary),
            (
                if state.bluetooth {
                    "关闭蓝牙"
                } else {
                    "开启蓝牙"
                },
                Radio,
            ),
            ("蓝牙文件传送", System("fsquirt.exe")),
            ("蓝牙和设备设置", Page(page::BLUETOOTH)),
        ],
        "volume" => vec![
            ("声音设置", Page(page::SOUND)),
            ("打开音量混合器", Page(page::MIXER)),
            ("选择输出设备", Page(page::OUTPUT)),
            (
                if state.muted {
                    "取消静音"
                } else {
                    "静音"
                },
                Mute,
            ),
            ("音量面板", Primary),
            ("\x1f更多声音设置", System("mmsys.cpl")),
        ],
        "usb" => vec![
            ("安全删除硬件和弹出媒体", Primary),
            ("文件管理器", Files),
            ("USB 设置", System("ms-settings:usb")),
        ],
        "ime" | "ime_mode" => vec![
            ("选择键盘布局", Primary),
            ("切换输入法", Input),
            ("切换中 / 英模式", ImeMode),
            ("语言和区域", System("ms-settings:regionlanguage")),
        ],
        "touch_kb" => vec![
            ("打开触摸键盘", Primary),
            ("键盘设置", Page(page::KEYBOARD)),
            dock,
        ],
        "pen" => vec![
            ("打开笔菜单", Primary),
            ("笔和 Windows Ink", System("ms-settings:pen")),
            dock,
        ],
        "mic" => vec![
            (
                if state.mic_muted {
                    "取消静音麦克风"
                } else {
                    "静音麦克风"
                },
                Primary,
            ),
            ("麦克风权限", System("ms-settings:privacy-microphone")),
            ("输入设备", Page(page::MIC)),
        ],
        "snip" => vec![
            ("立即截屏", Primary),
            ("文件管理器", Files),
            ("键盘设置", Page(page::KEYBOARD)),
        ],
        "monitor" => vec![
            ("打开性能面板", Primary),
            task,
            (
                if state.detail {
                    "只显示监控图标"
                } else {
                    "展开实时数据"
                },
                Detail,
            ),
            ("\x1f实时监控设置", Page(page::STATS)),
        ],
        "notif" => vec![
            ("打开通知中心", Primary),
            notify,
            ("清空所有通知", Clear),
            dock,
        ],
        "control_center" => vec![("打开控制中心", Primary), ("编辑快捷设置", Edit), dock],
        "show_desktop" => vec![
            ("显示桌面", Primary),
            (
                if state.desktop_icons {
                    "隐藏桌面图标"
                } else {
                    "显示桌面图标"
                },
                DesktopIcons,
            ),
            ("个性化设置", Page(page::THEME)),
        ],
        "live_activity" => vec![
            ("隐私与活动", Primary),
            ("应用权限管理", Page(page::PRIVACY)),
            dock,
        ],
        "overflow" => vec![("显示隐藏的图标", Primary), ("刷新托盘图标", Refresh), dock],
        "luma-battery" => vec![
            ("电源计划", Page(page::PLAN)),
            ("电源和睡眠", System("ms-settings:powersleep")),
            ("节电模式", System("ms-settings:batterysaver")),
            dock,
        ],
        "luma-ras-vpn" => vec![
            ("管理 VPN 连接", System("ms-settings:network-vpn")),
            ("网络和 Internet 设置", Page(page::NETWORK)),
            dock,
        ],
        "luma-update-restart" => vec![
            ("Windows 更新", System("ms-settings:windowsupdate")),
            (
                "重启选项",
                System("ms-settings:windowsupdate-restartoptions"),
            ),
            ("更新历史记录", System("ms-settings:windowsupdate-history")),
            dock,
        ],
        _ => vec![task, dock],
    }
}

// 只展示可核实的进程文件名，不展示用户目录。
pub fn identity(item: &TrayItemWire) -> String {
    let exe = item
        .exe_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let tip = item.tooltip.lines().next().unwrap_or("").trim();
    if exe.is_empty() {
        if item.pid != 0 {
            return format!("PID {} · {tip}", item.pid);
        }
        if tip.is_empty() {
            return "未提供应用信息".into();
        }
        return tip.into();
    }
    if tip.is_empty() || tip.eq_ignore_ascii_case(exe) {
        return exe.into();
    }
    format!("{exe} · {tip}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn module_actions_keep_their_position_when_labels_change() {
        for id in [
            "wifi",
            "ethernet",
            "network_dual",
            "bluetooth",
            "volume",
            "mic",
            "monitor",
            "notif",
            "clock",
            "pen",
            "touch_kb",
            "usb",
            "ime",
            "ime_mode",
            "live_activity",
            "control_center",
            "show_desktop",
            "overflow",
            "snip",
            "luma-battery",
            "luma-ras-vpn",
            "luma-update-restart",
        ] {
            let a = rows(id, State::default());
            let b = rows(
                id,
                State {
                    wifi: true,
                    bluetooth: true,
                    muted: true,
                    mic_muted: true,
                    detail: true,
                    seconds: true,
                    desktop_icons: true,
                },
            );
            assert!(a.len() >= 3, "{id}");
            assert!(a.iter().map(|r| r.1).eq(b.iter().map(|r| r.1)));
        }
        assert_eq!(
            rows("clock", State::default())[0].1,
            Action::System("ms-settings:dateandtime")
        );
        assert!(
            !rows("ethernet", State::default())
                .iter()
                .any(|r| r.1 == Action::Radio)
        );
    }
}
