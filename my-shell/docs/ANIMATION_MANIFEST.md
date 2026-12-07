# LumaShell / Luma Files 统一动效规范与验收清单（r134 · Q16 彻底闭环 + 侧栏目录树）

## 一、统一动效规范

- **时长分级**：
  - 微交互（悬停/按压/菜单展开/收起）：`120–180ms`
  - 视图切换（目录共享轴、视图交叉淡入缩放、此电脑卡片浮现）：`180–240ms`
  - 面板伸缩（侧栏、双栏、预览窗格宽度过渡）：`200–260ms`
- **缓动函数（`crates/shell-core/src/anim.rs`）**：
  - 进场与位移：`cubic-bezier(0.2, 0.0, 0.0, 1.0)`（`cubic_bezier_emphasized`）或临界阻尼弹簧（`SpringValue`）
  - 微交互入场：`ease-out`（`ease_out_cubic`）
  - 退场与折叠：`ease-in`（`ease_in_cubic`）或 1.4× 加速回弹（`PopupOriginAnim::close_to_origin`）
- **四态视觉标准**：
  - 悬停（Hover）：独立底色 + 描边高亮（非仅改透明度）
  - 按压（Press）：加深底色 + `1px` 向下内凹偏移
  - 禁用（Disabled）：明显降对比度（`rgba(0.45, 0.50, 0.58, 0.42)`）且屏蔽悬停/按压
  - 键盘焦点（Focus）：`1.5 DIP` `#60A5FA` 独立焦点环，与悬停态清晰区分
- **Windows 11 原生右上角三键规范**：
  - 尺寸 `46×32 DIP`、按钮间距 `0px`、图标 `10×10 DIP` 矢量绘制
  - 最小化/最大化：悬停 `rgba(1,1,1,0.085)` / 按压 `rgba(1,1,1,0.050)`
  - 关闭：悬停 `#C42B1C` / 按压 `#B0261A` + 纯白 `×`
- **系统动画关闭 / 高对比度降级**：
  - 启动时及收到 `WM_SETTINGCHANGE` 时实时查询 `SPI_GETCLIENTAREAANIMATION` 与 `SPI_GETHIGHCONTRAST`（并支持环境变量 `LUMA_REDUCE_MOTION=1` 便于自动化验证）
  - 一旦系统关闭动画或开启高对比度，`effective_motion_level()` 立即返回 `0`，所有 `TimedAnim`、`SharedAxisAnim`、`SpringValue`、`PopupOriginAnim` 瞬时切换至终态，绝不产生半透明残影，且不启动任何动画定时器
- **性能与零空闲 CPU**：
  - 所有动画均按需启动定时器并在 `step()` 收敛返回 `false` 的当帧立即 `KillTimer`，空闲时 0% CPU；支持 60fps–180fps 无掉帧渲染

## 二、逐控件验收清单

| 控件名 | 所属模块 | 四态实现（悬停/按压/禁用/焦点） | 时长 | 缓动 | 系统关闭动画/高对比度降级 |
| --- | --- | --- | --- | --- | --- |
| 主窗右上角三键（最小化/最大化/关闭） | Luma Files | 悬停/按压/原生46×32（#C42B1C/#B0261A） | 瞬时微交互 | 即时反馈 | 瞬时切换，无残影 |
| 工具栏按钮（新建/剪切/复制/粘贴/删除/重命名/压缩/全选/反选/取消选择/排序/视图切换/双栏/预览/更多） | Luma Files | 悬停+描边 / 按压+1px下沉 / 禁用降对比 / Tab `#60A5FA`焦点环 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 详细信息列头（名称/修改日期/创建时间/类型/扩展名/大小/标记） | Luma Files | 悬停+描边 / 按压+1px下沉 / 列分隔线高亮 | 120ms | ease-out | 瞬时切换，无残影 |
| 侧栏每项（快速访问/此电脑/盘符/网络/WSL/回收站/标记） | Luma Files | 悬停+描边 / 按压+1px下沉 / 选中态区分 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 标签页 + 标签关闭 `×` + `+` 新建标签 | Luma Files | 悬停+描边 / 按压+1px下沉 / 激活态区分 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 导航栏按钮（`←` `→` `↑` `↻`） | Luma Files | 悬停+描边 / 按压+1px下沉 / 禁用降对比 / Tab焦点环 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 地址栏 + 面包屑段 + 复制路径按钮 | Luma Files | 悬停+描边 / 按压+1px下沉 / 编辑态 `#60A5FA` 焦点环 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 搜索框 + 搜索清除 `×` 按钮 | Luma Files | 悬停+描边 / 按压+1px下沉 / 输入态 `#60A5FA` 焦点环 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 文件行 / 网格项 / 此电脑驱动器卡片 | Luma Files | 悬停+描边 / 按压+1px下沉 / 主选中 `#60A5FA` 焦点环 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 右键菜单项与二级子菜单项 | Luma Files | 悬停+描边 / 按压+1px下沉 / 禁用降对比 / 激活态高亮 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 独立进度窗（标题栏原生三键 + 暂停/继续/取消传输/打开目标文件夹/关闭） | Luma Files | 原生DWM 46×32标题栏 + 按钮悬停/按压+1px下沉/Tab `#60A5FA` 焦点环 | 120ms | 即时反馈 | 瞬时切换，无残影 |
| 关闭确认对话框（`#32770` 是/否/取消三键）与内嵌弹窗（打开方式/快速预览） | Luma Files | `#32770` 原生Win11四态与三键；内嵌弹窗 46×32 `#C42B1C/#B0261A` 关闭键 | 120–160ms | ease-out / ease-in | 瞬时切换，无残影 |
| 目录共享轴进退（进入/返回/上级） | Luma Files (Q16-P2) | 内容区共享轴平移（`±22 DIP`）+ `0.97→1.0` 缩放 | 210ms | cubic-bezier(0.2,0,0,1) | 瞬时切换 `(0, 1.0, 1.0)` |
| 此电脑驱动器卡片浮现 | Luma Files (Q16-P2) | 错峰上浮（`12 DIP → 0`）+ 渐现 | 220ms | ease-out | 瞬时呈现，无半透明残影 |
| 视图切换交叉淡入缩放（列表/网格/详情） | Luma Files (Q16-P2) | 交叉缩放（`0.97→1.0`）+ 平滑过渡 | 200ms | cubic-bezier(0.2,0,0,1) | 瞬时切换，无残影 |
| 侧栏平滑伸缩（折叠/展开） | Luma Files (Q16-P2) | 宽度 `0 ↔ 196 DIP` 平滑伸缩 + 严格裁剪 | 220ms | 展开 cubic-bezier(0.2,0,0,1) / 折叠 ease-in | 瞬时切换宽度，无残影 |
| 双栏平滑伸缩（开/关双栏） | Luma Files (Q16-P2) | 左右栏比例 `100/0 ↔ 50/50` 平滑过渡 | 240ms | 展开 cubic-bezier(0.2,0,0,1) / 收起 ease-in | 瞬时切换布局，无残影 |
| 预览窗格平滑伸缩（开/关预览） | Luma Files (Q16-P2) | 右侧宽度 `0 ↔ 268 DIP` 平滑伸缩 + 严格裁剪 | 230ms | 展开 cubic-bezier(0.2,0,0,1) / 收起 ease-in | 瞬时切换宽度，无残影 |
| 弹窗/右键菜单源点缩放 | Luma Files (Q16-P2) | 菜单/子菜单/弹窗从触发源点缩放展开，关闭缩回源点 | 展开 160ms / 关闭 120ms | 弹簧（退场 1.4× 加速） | 瞬时显隐，无半透明残影 |
| `Luma 设置` 窗口右上角关闭键及设置项按钮 | 壳层 (`gpu-raw`) | 46×32 DIP `#C42B1C/#B0261A` + `10×10` 纯白 `×`；按钮悬停+描边/按压+1px下沉 | 120–160ms | ease-out | 瞬时切换，无残影 |
| Dock 图标 | 壳层 (`gpu-raw` / `shell-host`) | 悬停底色+描边+抬升 / 激活焦点 `#60A5FA` 描边 / 弹簧动画 | 160ms | hover_wave 弹簧 | 瞬时切换，无残影 |
| 开始菜单左列表项与右侧磁贴 | 壳层 (`gpu-raw` / `shell-host`) | 悬停底色+描边 / 按压+1px下沉 / 选中焦点环 | 140–180ms | entrance 弹簧 | 瞬时切换，无残影 |
| 顶栏各按钮（开始/控制中心/音量/隐私/监控/托盘图标/时钟/通知/溢出） | 壳层 (`gpu-raw` / `shell-host`) | 悬停底色+描边 / 按压+1px下沉 / 激活态高亮 | 120–160ms | ease-out | 瞬时切换，无残影 |
| 托盘溢出项 | 壳层 (`gpu-raw` / `shell-host`) | 悬停底色+强调描边+Reveal高光 | 120–160ms | ease-out | 瞬时切换，无残影 |
| Alt+Tab 卡片与分组筛选条 | 壳层 (`gpu-raw` / `shell-host`) | 悬停高亮+描边 / 当前焦点卡片突出与3D展开 | 240ms | flight 弹簧 | 瞬时切换，无残影 |
| 壳层右键菜单项 | 壳层 (`gpu-raw` / `shell-host`) | 弹簧滑行悬停底色 / 禁用降对比 / 源点展开 | 140–180ms | glide 弹簧 | 瞬时切换，无残影 |
| 桌面图标与文件夹卡片 | 壳层 (`gpu-raw` / `shell-host`) | 悬停缩放+描边高亮 / 选中态区分 | 160ms | hover_wave 弹簧 | 瞬时切换，无残影 |

| 边缘橡皮筋阻尼（顶/底过滚回弹） | Luma Files (Q16-P3) | 最大 `±28 DIP` 渐进阻尼偏移，松手临界阻尼归零 | ~200ms | 临界阻尼弹簧 (`OverscrollRubberBand`) | 严格锁定 `0.0`，无回弹 |
| 动态自动展开滚动条 | Luma Files (Q16-P3) | 静止 `5.0 DIP` 低透明细条 ↔ 悬停/滚动 `8.5 DIP` 提亮 | 140ms | cubic-bezier(0.2,0,0,1) | 瞬时切换宽度与透明度 |
| 列表排序/重排 FLIP 飞入 | Luma Files (Q16-P3) | 记录旧行 Y 坐标平滑滑入新位（`>80` 项自动降级瞬切） | 200ms | cubic-bezier(0.2,0,0,1) | 瞬时切换，无残影 |
| 加载骨架屏呼吸占位 | Luma Files (Q16-P3) | 目录加载且空列表时显示 6 行圆角骨架占位条 | 连续脉冲（仅加载期间） | 正弦柔和脉冲 | 静态 6% 对比度骨架，无脉冲 |
| 挂线摆锤拖拽胶囊物理 | Luma Files (Q16-P3) | 按水平拖拽速度驱动单摆倾角（最大 `±14°`），停稳归零 | ~260ms | 欠阻尼单摆 (`PendulumState`) | 始终 `0°` 无倾斜 |
| 底部 Toast 通知滑入 | Luma Files (Q16-P3) | 自底部 `+10 DIP` 上滑并淡入 | 160ms | cubic-bezier(0.2,0,0,1) | 瞬时显示，无半透明残影 |
| Dock 进度环独立探针（`shell-host --ring-probe`） | 壳层 (`shell-host`) | 脱离桌面独立运行 `DockTransferRingAnim`，支持 `LUMA_TEST_TRANSFER_SNAPSHOT` | 渐入/1.2s绿持/350ms淡出 | `SpringValue::smooth` | 瞬时切换状态，无残影 |

| 缩略图/图标首次解码淡入 | Luma Files (Q16-P3) | 首次解码命中 `DrawBitmap` `0→1` 淡入；已缓存直接 `1.0`；失败显示确定矢量占位 | 160ms | ease-out | 瞬时 `1.0`，无闪烁 |
| 侧栏驱动器/子目录树展开（`▸`/`▾`） | Luma Files (r134) | 支持 Windows 左侧驱动器及最多 3 级子目录展开/收起，四态反馈+缩进 | 展开 200ms / 收起 160ms | cubic-bezier(0.2,0,0,1) / ease-in | 瞬时展开/收起，无残影 |

## 三、r131 验收闭环说明与 Windows 原生行为注释

- **按下态与三键生命周期**：`WM_LBUTTONDOWN` 立即写入 `pressed_pos` 并置 `pressed_button` 捕获鼠标，按住期间持续渲染加深+`1px`下沉及关闭键 `#B0261A`；仅在 `WM_LBUTTONUP` 仍命中同一按钮时才执行动作（拖离后松手自动取消），与 Windows 11 原生按钮一致。
- **真实墙钟 `dt` 推进**：所有 `TimedAnim`、`SharedAxisAnim`、`PopupOriginAnim` 与 `140ms` 微交互悬停插值均按 `Instant::now()` 真实帧间隔推进，不再受 Win32 15.6ms 定时器粒度拖慢；`PopupOriginAnim` 精确 160ms 展开 / 120ms 退场。
- **二级右键菜单不透明底板**：`SendTo` 与 `ExtSub` 二级子菜单与一级菜单共享 `a: 0.996` 不透明深色底板并严格裁剪，杜绝下方文件列表透字。
- **键盘焦点零黑洞**：`focusable_hits` 在每帧渲染时动态收集全部已启用的可聚焦控件，`Tab` / `Shift+Tab` 仅在真实可见控件间循环，按 `Enter` / `Space` 直接执行当前焦点控件。
- **壳层 24 个控件统一四态接口**：`gpu-raw` 新增 `ControlFeedbackState { hovered, pressed, disabled, focused }` 与 `set_shell_pointer_pressed(bool)`，由 `shell-host` 全部 19 处 `WM_LBUTTONDOWN` / 11 处 `WM_LBUTTONUP` 实时同步到渲染层。
- **Windows 原生无禁用态控件说明**：桌面图标、运行中的 Dock 应用图标、Alt+Tab 实况窗口卡片、顶栏时钟/托盘通知图标、排序/视图/双栏/预览/更多开关按钮在 Windows 11 原生交互中始终处于可操作状态，无“禁用”业务语义（其底层渲染接口仍通过 `ControlFeedbackState::disabled` 统一支持，按需可置灰）；有明确禁用业务语义的控件（如无历史时的后退/前进、在「此电脑」根节点的上级目录、无选中项时的剪切/复制/重命名/压缩/删除/取消选择、无剪贴板时的粘贴、多选时的右键重命名）均已完整实现低对比禁用态并屏蔽悬停/按压/焦点。
