# 设置、状态栏和终端的交互约定

## 页面结构与操作

- 主页 → 系统 → 关于本机。第一组是计算机名、设备型号与 Windows 版本，第二组是处理器、系统架构和内存，第三组是运行时间和供电。数据来自系统快照，未知值保持不可用。搜索仍按原字段索引，定位到对应组。
- 主页 → 蓝牙和其他设备。小窗口按可用宽度折列，设备卡片包含图标、设备名、状态或用途和可用操作。蓝牙、打印机、输出设备、麦克风、显示、鼠标和键盘直接进入 Luma。摄像头、USB、笔、触摸板、自动播放等带 Windows 标记的卡片打开对应系统页，受版本、驱动和硬件支持影响。
- 打印机和扫描仪（页面 35）。显示系统打印队列名称、任务数、异常提示和默认标识。可以设为默认并回读。队列、首选项调用 PrintUI，添加设备打开系统页。扫描仪目前通过系统页添加和管理。枚举在工作线程执行，不读取待打印文档名称。
- 系统 → 声音 → 输出设备或麦克风。点击设备主体设置常规默认端点，卡片底部单独设置通话端点。键盘 Enter 选择常规，Ctrl+Enter 选择通信。音量卡上的图标控制静音。左右键在滑块上调整数值，Ctrl+左右切换卡片。提交前枚举活动设备，核对 ID 和方向，回读失败时仅尝试恢复本次改动且仍指向目标的角色。Windows 的策略配置接口可能不可用，失败时保留控制面板入口。
- 网络和 Internet → Wi-Fi。无线电和移动热点使用与其他设置一致的开关间距。附近网络使用无框行，点击展开操作。分组右侧刷新只触发一次扫描。已保存的网络为独立页。等待系统写入和回读时在操作的开关内显示弧线，错误有明确提示。动效关闭时使用静态等待标记。
- 状态栏 → 托盘。按下后超过拖动阈值才开始拖动，图标跟随原抓取点。拖到展开区收纳，拖到顶栏槽位或托盘箭头固定。取消和无效落点不改配置。按系统状态补充打印、电池、Windows VPN 和更新重启标记。位置隐私、第三方 VPN、未被系统上报的更新不作额外推断。
- 终端 → 标签页右键。使用共享菜单和同项按下松手的操作规则，包含标签颜色、重命名和分屏。应用开启鼠标报告时转发事件，备用屏幕未请求鼠标报告时不发伪造事件，Shift 拖动保留本地选区。退出接管状态后清理旧选区。

## 共享组件和绑定

| 组件定义 | 页面调用 |
| --- | --- |
| crates/luma-ui/src/control_panel.rs、device_panel.rs | apps/luma-settings/src/win_app/view.rs 与导航、打印机、无线列表、音频后端 |
| crates/luma-ui/src/widgets.rs、click_feedback.rs、control_center/view.rs | 设置与状态栏的按钮、无框行、微光和点击填充 |
| crates/luma-ui/src/tray_drag.rs、icons.rs | crates/gpu-raw/src、apps/shell-host/src/main.rs、tray_system.rs、tray_model.rs |
| crates/luma-ui/src/menu.rs、tab_menu.rs | apps/luma-terminal/src/ui/tab_menu.rs、ui/window.rs、ui/render.rs |

UI Studio 的 Shell 专属组件区展示等待环、附近网络刷新、设备概览和托盘拖动。动画由共享库维护。屏幕取证和构建清单见独立工作目录 phase3/delivery.md。

## 系统对照

微软的[声音设备操作说明](https://support.microsoft.com/en-us/windows/hardware/audio/fix-sound-or-audio-problems-in-windows)支持选择输出端点。[设备角色](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-roles)区分控制台、多媒体和通信。Luma 设置将前两者作为常规用途，通话单独选择。

[EnumPrinters](https://learn.microsoft.com/en-us/windows/win32/printdocs/enumprinters) 枚举已安装的本地与已连接打印机。[PrintUI](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/rundll32-printui) 提供队列与首选项。驱动专用对话框、完整的扫描仪管理和所有系统图标尚未全部内置。
