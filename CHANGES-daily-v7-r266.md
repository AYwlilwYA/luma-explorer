# LumaShell Daily v7 — r266 变更说明

## 一、P0：修复 Alt+Tab 松手提交后不切换前台窗口（`apps/shell-host/src/window_actions.rs`）
- **根因**：`FocusRequest::run` 在后台线程 `luma-focus` 中直接调用 `SetForegroundWindow`，缺少前台锁授权（未执行 `SendInput` / `AllowSetForegroundWindow` / `AttachThreadInput`），在纯键盘或消息驱动的 Alt+Tab 提交时因最后输入仍归属前台进程而被 Windows 前台锁拒绝；同时 `500ms` stale 阈值与 `sync_channel(16)::try_send` 在高负载下存在静默丢弃风险。
- **修复**：
  - 在 `FocusRequest::run` 中补齐完整前台锁授权序列：`SendInput` 注入 dummy 键（`VK 0xE8`，`dwExtraInfo = 0x5348_454C`，已被 `input_hooks` fast-path 放行）→ `AllowSetForegroundWindow(ASFW_ANY)` → `AttachThreadInput` 关联当前线程与前台/目标窗口线程 → `SetWindowPos(HWND_TOP)` + `BringWindowToTop` + `SetForegroundWindow` → 逆序 `AttachThreadInput(false)` 解除关联。
  - 检查 `SetForegroundWindow` 返回值，失败时通过 `log_input_event("perf", ...)` 记录目标/前后前台句柄与 attach 状态。
  - 将 `FocusRequest` 派发队列由 `try_send` 改为最新优先 `FocusQueue`（`Mutex<Option<FocusRequest>> + Condvar`），彻底消除静默丢弃；stale 阈值提升至 `1500ms` 并保留 PID/TID 防句柄复用校验。
  - 完整保留 Dock 点击已激活窗口时的 toggle-minimize 语义与最小化窗口 `SW_RESTORE` 恢复逻辑。

## 二、P0：修复 Alt+Tab 最小化应用卡片空白与纹理自愈
- **最小化窗口捕获与全黑过滤（`crates/platform-win32/src/window_capture.rs`）**：
  - 移除 `capture_window_bgra` 开头对 `IsIconic(hwnd)` 的直接 `return None` 放弃逻辑；对最小化窗口在 parked 尺寸过小时自动读取 `GetWindowPlacement.rcNormalPosition` 尝试 `PrintWindow(PW_RENDERFULLCONTENT)`，并通过 `captured_bgra_has_visible_content` 过滤全零/全黑/纯色占位帧，既保留已捕获过的有效快照不被黑帧覆盖，又能拿到仍保有有效 DWM 表面的最小化窗口画面。
  - `WindowCaptureWorker` 新增失败短延迟（120ms，可被新批次立即打断）单次重试机制，覆盖 35ms `WM_NULL` 探活超时或瞬态 `PrintWindow` 失败。
  - 新增低优先级不抢占 Alt+Tab 批次的单窗预捕获 `request_single`。
- **焦点预捕获与 GPU 设备重建自愈（`apps/shell-host/src/main.rs`）**：
  - 在 `SystemEvent::FocusChanged(Some(wid))` 时对尚未缓存纹理的活动窗口执行一次非抢占预捕获，窗口被最小化前即已有快照并在最小化后跨状态复用、恢复后刷新。
  - `recreate_shared_gpu` 设备丢失重建后自动清理 `window_tex_keys` 中失效的 GPU 键，并在 Alt+Tab 打开时立即重新入队捕获；`render_alttab_internal` 传参时同步校验 `gpu.has_icon_key`。
- **未捕获最小化窗口降级为「应用大图标 + 标题」卡片（`crates/gpu-raw/src/lib.rs`）**：
  - 修正 `draw_window_card` 无纹理分支的 3D 投影可视中心计算（对齐 `-56°` 透视四边形实际可见区域），绘制带柔光玻璃徽章底座的应用大图标（缺失图标时自动降级为应用首字母徽章）+ 清晰标题，不再出现空白默认占位框。

## 三、UI 修复：空白区点击反馈改为纯圆形柔光波纹，对齐 UI Studio（`crates/luma-ui/src/click_feedback.rs`）
- **根因**：`spawn_click_halo` 原先沿用调用方 `RipplePool` 的 `WaterRim` 样式，并把裁剪区设成半径 `r` 的圆形圆角矩形，导致 `draw_ripple_for_layer` 在外圈额外画出 1.25px 白色硬描边圆环，与中心扩散渐变叠加形成双层靶心。
- **修复**：`spawn_click_halo` 改为固定 `ClickEffectStyle::LocalPool`（`rim_alpha = 0` 无外环描边、`water_soft_brush` 纯净径向柔光扩散，无双层圆点）并放宽矩形裁剪边界（`clip_radius = 0`），彻底消除硬边框与裁切边缘，与 UI Studio 空白背景点击波纹观感一致；同步覆盖全壳层弹窗、顶栏及独立应用。

## 四、P0：`luma-terminal` 键盘转译与剪贴板全面对齐标准终端（xterm / Windows Terminal）
- **Alt 组合透传与系统键边界（`apps/luma-terminal/src/ui/window.rs`、`ui.rs`、`terminal.rs`）**：
  - 消息循环与 `window_proc` 统一放行 `WM_KEYDOWN | WM_SYSKEYDOWN`（仅将 `Alt+Tab` / `Alt+Space` / `Alt+F4` 保留给系统处理），并新增 `WM_SYSCHAR` 处理，通过 `char_input_bytes(text, true)` 为 `Alt + 可打印字符` 补齐 ESC Meta 前缀（如 `Alt+V` → `1B 76`、`Alt+Shift+V` → `1B 56`），彻底解决 Claude Code `Alt+V` 图片粘贴无响应问题。
  - 区分 Windows `AltGr`（`VK_LCONTROL + VK_RMENU`），避免 `AltGr` 布局误触发 `Ctrl` 快捷键。
- **Backspace / Enter / 导航键与单次投递保证（`apps/luma-terminal/src/terminal.rs`、`ui/panes.rs`）**：
  - `key_bytes` 补齐 `Backspace` → `0x7F`、`Ctrl+Backspace` / `Shift+Backspace` → `0x08`、`Alt+Backspace` → `1B 7F`、`Ctrl+Alt+Backspace` → `1B 08`，并在消费后返回 `LRESULT(1)` 跳过 `TranslateMessage`，保证单次按键只发 1 字节、不与 `WM_CHAR` 重复投递。
  - `Shift+Enter` / `Alt+Enter` → `1B 0D`、`Ctrl+Space` → `00`、`Shift+Tab` → `1B 5B 5A`、`Delete` → `CSI 3~` 完整保持；`Alt+方向键` 仅在实际切换分屏焦点时消费，未消费时自动回落发送 `CSI 1;3X`。
- **SGR 鼠标修饰键补全（`apps/luma-terminal/src/ui.rs`）**：
  - `report_pointer` 补全 `shift = 4`（与 `alt = 8`、`ctrl = 16` 组成完整 xterm SGR 修饰位）。
- **剪贴板 4 MiB 上限与图片区分（`apps/luma-terminal/src/clipboard.rs`、`ui.rs`）**：
  - `clipboard::read_detailed` 将文本上限提升至 `4 MiB`（对齐 `bridge.rs::INPUT_LIMIT`），并精准区分 `Text` / `ImageOnly`（`CF_DIB` / `CF_DIBV5` / `CF_BITMAP` / `PNG`）/ `Empty` / `TooLarge` / `Unavailable`。
  - 剪贴板仅有图片时按 `Ctrl+V` 不再误报 1 MiB 错误也不弹粘贴确认框（普通 `Ctrl+V` 透传 `0x16`，`Alt+V` 透传 `1B 76` 供 Claude Code 直接读图）；超限时准确提示「剪贴板文本超过 4 MiB 上限」。
