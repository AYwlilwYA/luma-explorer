# r266 独立开发续作 · 构建 16

[界面树](R266_SURFACE_MAP.md) · [上轮增量审查](R266_INCREMENTAL_REVIEW.md) · [设计规则](LUMA_UI_DESIGN_SPEC.md)

## 入口和交互约定

- 从顶栏、控制中心和 Dock 进入同一个设置应用。支持按页号接收请求，已有窗口复用，最小化时恢复。打开时取所在屏幕工作区。协作范围限于 Luma 入口，不拦截第三方调用，不写入用户的系统接管偏好。系统子项显式打开，不因启动器结束再派发第二条路径。控制面板和 Windows 设置的 110 条目录记录含两个总入口，按分类和别名搜索。目录为外部导航，受版本、策略和硬件影响。不能宣称已完全替代 Windows 设置。
- 主页 20 个快捷入口，按有效宽度排列 1 至 3 列。悬停、焦点、搜索、选中和滚动使用 luma-ui 的控件。左侧切分类，面包屑向上，后退恢复历史。特殊字符、密码等不进入搜索日志。电源动作经确认，监视和磁贴池修正见界面树。
- 无线网络使用紧凑无框列表，当前网络与附近网络分开。设置中展开所选行，WPA2 个人版密码输入只显示圆点，Esc 收起。已有系统配置按网卡和配置名连接。新开放或 WPA2 个人网络为临时连接，暂不创建持久配置。独立读取已保存列表，含离线配置。忘记需确认，不支持忘记当前网络。未配置的企业网络、WPA3、隐藏网络的完整流程尚未在设置页实现。无服务时保留一个重试入口。主壳快速浮窗与设置共享行视觉，表单和后台连接逻辑仍有差别。
- 统一设置可切换终端字体。终端 Ctrl+, → 文字与光标 → 字体，方向键预览，Enter 确认草稿，Ctrl+S 保存。自动使用内存加载的 [JetBrains Mono 2.304](https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304)，四种字形与 OFL 见 vendor/jetbrains-mono。按实际 DirectWrite 字宽排版，保留全高网格符号。未安装字体回退，不向系统安装。旧配置仍可读取，新的字体字段保存在 %LOCALAPPDATA%/LumaShell/terminal-v5.json。字体变化只广播无参数刷新通知，编辑时保护草稿。终端日志默认关闭，可在专用测试进程使用 LUMA_TERMINAL_LOG=debug。
- 工作区仅处理可重新验证的已打开窗口。保存和撤销不启动应用，不保存标题。变化中的屏幕、最大化、最小化、跨权限窗口不保证还原。控制中心音频端点在后台更新，极小窗口收起媒体区。虚拟声卡只检验枚举，不能代表物理播放效果。

## 共享组件及业务入口

| 组件库 crates/luma-ui/src | 调用方 | 证据 |
| --- | --- | --- |
| control_panel.rs 中 PanelPainter、WirelessRow，control_center/view.rs | luma-settings 的 win_app/view.rs、wireless.rs、shell-host 的 build_quick_list_visuals | 客机设置页截图、共用行命中及焦点测试 |
| settings.rs、scheme_picker.rs、terminal_fonts.rs、terminal_blocks.rs | luma-terminal 的 ui/settings.rs、ui/render.rs、luma-settings 的 win_app/terminal.rs | 10 个候选、四种真实字形、实测字宽 9.6 与 8.796875 DIP |
| dialog.rs | luma-files 的 engine_worker.rs、transfer_conflicts.rs | 递归合并、恢复收据、替换备份、备用流回读测试 |
| control_center.rs、control_center/navigation.rs | shell-host 与 luma-ui-studio | 96、120、144 DPI 离屏组件、快捷键和候选池测试 |

## 结果与缺口

Win10 17763 客机 16 组常规测试 579 通过、0 失败、7 跳过。其中 6 个环境相关测试另跑通过，另 1 个是手动驱动的布局窗口，已开窗并关闭。另以启用 USN 的模式复跑硬链接测试，读到 5 条记录，保留 2 个别名。工作区恢复两扇窗口，跳过一个失效目标，撤销后前台不变。普通启动 Ctrl+Alt+Q 退出和热键冲突保护均通过。缓存查找 1000 次的 P95 为 37.2 微秒，无法代表扩展首次加载或完整右键菜单延时。

独立副本已补充递归复制冲突和已备份文件的手工恢复。目录移动不拆分，现有跨卷撤销和显式清理已过测试。普通权限不能读取 USN 时定期重建可见快照。HEIC、RAW 取决于 WIC 解码器或缩略图，Office 以静态预览和可提取文本为主。

尚缺真实 Wi-Fi、蓝牙及硬件控制、多屏混合 DPI、真实 UHD 770 负载比对、ACL 全量保真、断电恢复、UNC / MTP / 云文件 / 跨应用拖放、独立压缩格式完整支持、Office 原版式、Win11 托盘接管、虚拟桌面桥、无 Explorer 登录恢复和 ITaskbarList3 兼容。不将静态目录、模拟数据或离屏组件计作这些能力的硬件验收。
