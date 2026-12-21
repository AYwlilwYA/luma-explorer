# LumaShell Daily v7 — r265 变更说明

## 一、P0：`luma-files` 右键 Shell 扩展速度重做（一次性出全 + 按需空闲退出 + 悬停防抖）

### 1. 一次性出全，彻底移除两段式与折叠
- 删除异步补丁 `WM_APP_CTX_EXTS_READY`、`ctx_menu_loading_exts`、「正在加载系统扩展…」占位条目，以及 `max_inline_exts` / 「更多扩展选项」折叠逻辑。
- 新增同步一次性解析入口 `shell_ext::resolve_context_menu_items_one_shot` 与 `populate_context_menu_exts_one_shot`：右键按下瞬间按 **精确路径缓存 → 类别桶缓存 → 纯注册表静态项 + 同步等待已热 helper（250ms 超时降级）** 一次性绘制完整菜单，不再出现先空后长或条目数跳变。

### 2. 纯注册表静态项枚举 + 签名失效
- `shell\<verb>`（默认值标题、Icon、Extended、LegacyDisable、AppliesTo）与 `shellex\ContextMenuHandlers`（含 `Blocked`、`SuppressionPolicy`、`ContextMenuOptIn`、`WOW64`/架构过滤）完全只读注册表、不 `CoCreateInstance`、不加载 DLL。
- 注册表变化（安装/卸载软件）导致签名或 epoch 变更时自动失效重扫，确保静态条目与数量随时可用。

### 3. 按需启动 + 空闲自动退出单实例 Helper
- 新增命名管道持久服务模式 `--shell-helper serve`（命名管道 `\\.\pipe\luma-shell-ext-helper-v1`，单实例互斥锁 `Local\LumaShellExtHelperV1`，COM STA 单线程套间）。
- 不开机常驻、不启动时全量加载 DLL；仅在缓存未命中或后台预热需要时按需拉起，空闲 75 秒（`SHELL_HELPER_IDLE_EXIT_SECS = 75`）后自动退出释放全部 COM DLL 与内存。

### 4. 类别桶进程级长缓存 + 目录按需预热
- 桶缓存 TTL 由 60s 调整为进程生命周期内有效（`LIVE_CTX_TTL_OK_SECS = u64::MAX / 2`），仅在注册表 `ContextMenuHandlers` 签名或 epoch 变化时失效。
- 进入目录后仅后台预热该目录实际用到的桶（目录 / 空白背景 / 当前目录实际出现的扩展名），并区分单选与多选缓存键（`multi:*`），不拿单文件缓存冒充多选菜单。

### 5. 悬停按精确路径预热防抖纪律
- 鼠标在文件行停稳 250ms（`HOVER_PREWARM_DEBOUNCE_MS = 250`，`TIMER_HOVER_PREWARM = 109`）才入队精确路径预热；光标移动、滚轮滚动或触发右键立即取消计时，快速滑动列表全程 0 次触发。
- 先查桶缓存：同扩展名桶已命中直接复用，不重复触发按路径预热；全局单飞（新悬停覆盖旧任务、过期结果不入缓存），后台线程优先级设为 `THREAD_PRIORITY_BELOW_NORMAL`。

---

## 二、P0：`shell-host` 全局右键菜单补齐与「设置…」快捷跳转

### 1. 统一组件、观感与弹窗关闭联动
- 全壳层统一复用 `ContextMenuMode` 与 `render_luma_context_menu` 玻璃态渲染、`\x1f` 分隔线、悬停/弹出动画、键盘导航与边缘翻转。
- 新增 `is_context_menu_hwnd` 保护，防止弹出右键菜单时误关父弹窗（控制中心 / 快捷列表 / 音量弹窗 / 开始菜单）；点击任意菜单项后统一执行动作并关闭右键菜单与父弹窗（`dismiss_parent_popups_for_menu_action`）。
- 菜单保持精简（3–6 项 + 分隔线），所有菜单均包含「设置…」快捷入口，优先跳转 `luma-settings.exe --tab N` 对应页，无对应页时使用 `ms-settings:` URI 兜底。

### 2. 控制中心全面补齐右键（`control_center_wnd_proc`）
- 替换原先空实现 `WM_RBUTTONUP => LRESULT(0)`，覆盖全部 2 列快捷磁贴（WLAN、蓝牙、夜间模式、省电模式、飞行模式、移动热点、截屏、麦克风及各类启动/动作磁贴）、亮度与音量滑块、顶部搜索/编辑按钮、底部「Luma 设置 / 锁定屏幕」、媒体/监视卡片及空白背景（「编辑控制中心」+「设置…」），并向控制中心子页透传右键消息。

### 3. 开始菜单全元素统一右键（`launcher_wnd_proc` / `start_menu_v2`）
- 覆盖左侧 Alpha 应用列表、搜索结果、固定磁贴（打开 / 以管理员身份运行 / 固定或取消固定 / 调整大小 `1×1↔2×1` / 打开文件位置 / 设置…）、最近文件（跳转 `settings_page::FILES`）、剪贴板快捷条（粘贴 / 清空剪贴板 / `ms-settings:clipboard`）、字母索引网格与标题（跳转分组 / 回到顶部 / `settings_page::DOCK`）、应用文件夹及空白背景。

### 4. 顶栏系统模块、快捷列表行、音量输出与托盘/Dock 补齐
- 逐项补齐全部 `TopbarControlHit` 分支（WLAN、双网络、以太网、蓝牙、音量、USB、输入法/模式、触摸键盘、手写笔、麦克风、截屏、监视器、时钟、通知、控制中心、显示桌面、实时活动、溢出等），确保每个模块均有快捷动作 +「设置…」。
- 为 `quick_list_wnd_proc`（Wi-Fi 网络、蓝牙设备、USB 设备、以太网、输入法、投影/投屏/辅助功能）与 `volume_popup_wnd_proc`（音频输出设备）的每一行补齐右键菜单（连接/断开、忘记/弹出、属性与设置跳转）。
- 为现有 Dock 固定应用、托盘图标与固定控件菜单补齐「设置…」入口。
