# r266 增量审查与 Windows 对照

关键词 · Gemini、r260、r265、r266、Explorer、文件事务、GPU、控制中心、虚拟桌面、Shell、沙盒

## 证据范围

以 stability-review.md 的三个风险和 defects-log-20261218.md 最后一轮 r260 的现场记录为起点。r260、r265、r266 取自本地交付目录，未向网页端发送数据。r266 原包 SHA-256 为 0C6D19F9C98ED5AD869852A566A694C0394028219EC0F0DDC2EFCDAA8DDCD076。228 个源码、依赖清单与文档文件逐一比对原包一致。相邻差异见工作目录 evidence/delta.json，按路径计算，增加、移除及内容不同均计入。日用工作树到 r260 有 61 项，r260 到 r265 有 30 项，r265 到 r266 有 10 项。后两段以代码为准，变更说明用于索引。

## 影响使用的发现

| 优先级 | 证据和影响 | 处置及验收 |
|---|---|---|
| P0 | r260 之前审查的透明度恢复阻塞。r266 apps/shell-host/src/window_actions.rs 已用 clean_styles 队列，恢复前复核身份和代次，隐藏分支仍调用 peek_restore_window_ex。 | 普通样式路径已有改进，未覆盖卡住的外窗、队列满和隐藏恢复。需要保留窗口先恢复可见的行为。 |
| P0 | r266 同文件 FocusRequest::run 已改为只保留最新激活请求。仍在单个工作线程关联前台及弹窗输入队列，BringWindowToTop 同步调用。AllowSetForegroundWindow(ASFW_ANY) 的范围也超出当前目标。 | 挂起目标可能拖住后续激活。需要以跨线程弹窗挂起、无关窗口后续激活和前台回读验收，不能只看排队测试。 |
| P0 | watchdog_link.rs 用继承句柄与就绪事件，主循环检查 guard_exited_restoring_desktop。 | 老审查中的“只要创建成功就接管”已不符合源码。需分开测启动失败和接管后守护退出。 |
| P0 | r265 把文件扩展枚举改成持久辅助进程，但同步未命中仍可占 UI 250 ms。r266 的 10 项变化没有涉及文件菜单。 | 分开计量内存、管道和用户首帧。首次失败保留安全的静态命令，迟到结果不在指针下插入。 |
| P0 | r266 回收站恢复遇到第 999 个重名仍可退回原名，检查存在再重命名有竞态。控制中心释放滑块时可能把音量动作写到所有显示器。 | 独立副本补无覆盖提交与精确设备路由，见 restore.md 与 control.md。 |
| P1 | r266 修改了 Alt、退格、粘贴和空白点击光晕，未处理 ✢ 的格内缩放、UHD 770 新采样丢失和任务管理器定位写死 explorer.exe。 | 分别查字形几何、LUID、有效零和缺样、实际目录处理程序。图片粘贴和 Alt+Tab 前台结果仍需交互桌面。 |
| P1 | r266 平台捕获会过滤纯色帧，应用最小化时可能无可用图像。图标与标题只能说明降级生效。 | 单独检查纯色应用、窗口内容变化和设备重建。区分实况画面、旧快照和占位图。 |

## 与 Windows 的差异和下一步

1. **文件操作**。微软 [IFileOperation 标志](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags) 区分碰撞、撤销、静默失败和安全属性。r43 审计是历史记录。当前 crates/file-engine 为 0.7.0，operations/move_recovery.rs 有跨卷清单、撤销、保留编辑版与清理。应用 engine_worker.rs 有 RestoreRecycleItems、DiscardCrossVolumeBackup 及跨卷回归。普通复制 copy_single_file_cancellable 走分块读写、校长、刷新、暂存后提交，与引擎 CopyFileExW 路径不同。没有证据表明全链保留 ADS、稀疏标记、时间、所有者与 ACL。优先验证跨卷重启后恢复、原位置被占、断连、取消和备份清理。权限操作应分别定义继承与显式保留，拒绝静默提权。
2. **搜索**。interop.rs 的 hard_link_names 能查单路径别名，index.rs 的主键仍为 id，change 显式排除 HARD_LINK_CHANGE。改造应分离文件身份与目录项，别名表按卷、父目录、原名唯一，USN 断档重建并在事务完成后推进检查点。管理员采集端与普通查询端分别限制读写。测试双别名、只删一名、重命名、同名重建和权限收回。
3. **互操作与预览**。现有 interop.rs 覆盖拖放数据、权限描述符读取和占位状态。缺少 UNC 断网、MTP 实物、云占位召回与跨应用拒收的闭环。先测来源不变和落点正确，再开写入。格式按 ZIP、7z/RAR、Office 原版式、HEIC/RAW 分别记录读取、解包、写入、预览。系统安装了处理器也不能推断应用原生支持。
4. **右键和设置**。[资源管理器](https://support.microsoft.com/en-gb/windows/experience/fileexplorer/file-explorer-in-windows) 提供原生上下文菜单。Luma 追求首次展开即稳定和按项隐藏，开关只影响 Luma，不能当作卸载扩展。验证多选、背景、目录、同名命令、二级项、扩展更新与重开，不用裸管道耗时代替首帧。
5. **任务管理器**。微软 [GPU 指标说明](https://devblogs.microsoft.com/directx/gpus-in-the-task-manager/) 解释了最忙引擎与共享内存。[PDH 状态说明](https://learn.microsoft.com/en-us/windows/win32/perfctrs/checking-pdh-interface-return-values) 区分采样状态和函数成功。需要按 LUID 关联适配器和采样，空闲、缺样和无传感器分别呈现。不能因核显空闲移除真实适配器。虚拟机枚举不等于实体驱动或实体负载。
6. **控制中心**。微软 [显示亮度说明](https://support.microsoft.com/en-us/windows/hardware/display-graphics/change-display-brightness-and-color-in-windows) 提到外接屏常需独立调节。Luma 的多屏 DDC/CI 必须区分目标，合并写入需显式选择。每个后台查询需验证延迟、无设备、热拔插、关闭重开和媒体切换，不得因轮询抢占输入。
7. **M4**。已有 apps/tray-bridge 与主壳的快照传输，完整替代 Win11 托盘待测。[公开虚拟桌面接口](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ivirtualdesktopmanager) 提供成员查询与移窗，桌面切换能力另行探测。独立桥按用户会话隔离、握手协商版本、有限超时、连续失败熔断，重连前保留系统操作入口。Snap 用各屏工作区和 DPI 换算，四角先排除屏幕拼接边，再计连续停留，离开复位。工作区恢复先预览匹配结果，缺屏时回最近工作区，不自动关闭既有窗口。
8. **阶段二**。无 Explorer 模式与任务栏进度、徽章属于独立实验。先在可恢复的测试机验证启动健康检查、连续失败回落 Explorer、用户手动恢复、重登后不再循环，随后才验证 ITaskbarList3 兼容性。此次没有写 Winlogon、默认程序、主机权限或系统配置。

## 本地副本验收记录

Win10 17763 只在 D 盘 VMware 副本运行。原包 r265 与 r266 的既有沙盒记录各通过 477 与 480 项，各跳过 6 项。两个阶段的环境不完全相同。开发版独立构建，不替换日用版。

- **Win10 兼容**。常规测试发现任务管理器加载失败 0xC0000135，核对客机缺 dxcore.dll。GUI 又发现主壳入口缺失 0xC0000139，逐项核对导入表定位两个缺失的合成时钟入口。两处均按能力动态取址。无 DXCore 时保留 DXGI、KMT、PDH，缺合成时钟时允许取消的 16 ms 等待，硬件设备建立失败后允许 WARP。Win11 原生托盘和私有虚拟桌面能力不在本轮范围。
- **窗口切换**。应用窗口按页并行预热，在启动后再补一次未捕获项。命中框随实际投影和分页。受保护或缺图窗口先给出图标、标题。单色窗口和最小化窗口可能无预览。客机 996×705 的四窗样本，两轮首次可见采样时刻为 342 和 146 毫秒，四幅内容均已显示。第一轮 126 毫秒时尚不可见。采样时间仅标记观测点。离屏 WIC 测试分别核对 84 和 24 个图标及标题，不代表这些窗口都有实况。
- **定位**。有效关联为系统原生的路径探针通过。Luma 分支测试参数分离。客机另以 --select 启动，修复 8.3 短目录展开而文件路径未同步展开的问题。首个右击前截图已高亮并显示文本预览。未改主机默认程序。
- **右键**。样本文件打开约一秒再右击，118 ms 截图可见打印、编辑、记事本等命令。千次内存样本 P95 为 25 微秒。首次冷加载第三方扩展仍可能较慢。文件菜单未命中时的首屏等待预算为 90 ms，迟到项留到下次打开。设置只控制 Luma 已识别的条目，无法拆分上游已合并的同名动态命令。
- **文件引擎**。两项原本忽略的跨卷测试在客机 C 盘与独立 NTFS 测试盘 V 上通过，含重开、撤销、清理和并发保留双方。首次卸载失败，按本轮虚拟盘路径卸载后复核 Attached=False 和盘符消失。尚无系统断电、网络或设备断开场景证据。普通单文件复制保留具名流、常用属性与时间，DACL 使用目标继承。可备份替换仅限受支持的普通复制。回收站未用真实用户已删除内容验收。
- **回归**。最终 16 组 Release 测试 522 通过、6 忽略。单独补跑 6 项中 5 项通过，真实音频用例对默认端点的断言失败，客机声卡数为零。无音频设备只读用例通过。真实音频、媒体、DDC/CI、蓝牙及硬件 GPU 负载留待匹配设备。原始日志在工作目录 vm-out，脚本在 guestlab，详细边界见 delivery.md。

## Dock 和顶栏被置顶程序覆盖

原窗口已有 WS_EX_TOPMOST。同层窗口后来改变 Z 序仍可排在前面。见微软 [SetWindowPos](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos)。apps/shell-host/src/main.rs 的 maintain_shell_layers 在关键事件和已有 500 ms 轮询后核对可见外壳，80 ms 合并重复通知。crates/platform-win32/src/win32_impl.rs 的 repair_shell_z_order 仅处理本进程窗口。检查上方至多 64 个窗口，跳过不可见、隐藏桌面、最小化及不相交的窗口，给本程序浮窗、菜单和输入法让位。恢复顺序时不移动、不调整大小、不激活。Alt+Tab 期间暂停，保留原有全屏和主动避让规则。调试分类 luma::layers 只记录层名。

Win10 客机独立进程创建 796×705 无边框置顶窗，先在层级修复前的构建 11 上两次置顶，后在构建 12 上重复。EnumWindows 按 PID、窗口类及可见性定位，排除同名隐藏预览窗口。在 1309 和 1316 ms 的观测点旧版两栏仍在覆盖窗下方。新版首次确认恢复的观测点为 658 和 652 ms，前一观测点 153 和 163 ms 时仍在后面。两栏恢复后前台仍是覆盖窗，16 次记录的 active 都为 True。不能从离散采样推出精确时延或承诺永不被同层窗口覆盖。通知中心和通知横幅接入同一修复，未用真实到达通知、多屏、反复置顶的第三方工具验收。

构建 12 的常规测试仍为 522 通过和 6 忽略，菜单缓存 P95 为 30.5 微秒。窗口、符号、四窗切换、菜单与附加用例截图来自构建 11。旧脚本模拟 Ctrl+Alt+Q 未在 30 秒内完成退出。后续层级测试仅向本轮创建且核对 PID 的主壳线程投递 WM_QUIT，两个版本均正常退出，未据此认定快捷键通过。
