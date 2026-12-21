# LumaShell daily-v7 r243 变更说明

基于 `daily-v7` 合并树（保留全部 `luma-terminal` / `luma-settings` / `shell-host` / `luma-files` / `dialog.rs` / `icons.rs` 日用功能），完成以下 4 项改进：

## 1. 通用靠近放大滚动条 `LumaScrollBar`（纵向 + 横向共用）
- `crates/luma-ui/src/scrollbar.rs`、`crates/luma-ui/src/lib.rs`：
  - 将 `ScrollBar` 升级为同时支持 `ScrollOrientation::{Vertical, Horizontal}` 的通用控件，导出 `LumaScrollBar`（`ScrollBar` 别名）、`ScrollMetrics`、`ScrollOrientation`。
  - 纵向与横向共用靠近展开/离开收起动效（CLOSED 4px → OPEN 10px，0.12s 展开 / 0.17s 收起，16px 无障碍命中带，拖动中锁定不收起，减弱动效时瞬时切换）。
  - 新增 `horizontal_proximity_expand_collapse_drag_and_reduced_motion` 单测（含纵向原有 5 项单测，全部通过）。
- `crates/luma-ui/src/list_view.rs`：
  - `LumaListView` 纵向与底部横向滚动条统一改用 `LumaScrollBar`，新增 `ListViewHitKind::VerticalScrollBar` 与 `begin/update/end_vscroll_drag` / `pointer_leave`，所有使用 `LumaListView` 的页面自动获得一致交互。
- `apps/luma-ui-studio/src/main.rs`：
  - 新增 `LumaScrollBar` 纵横双演示卡片（左纵向、右横向），支持悬停放大、拖拽滚动与离场收起。

## 2. 任务管理器「详细信息」页 43 列真数据超集 + 原生行为
- `apps/luma-taskmgr/src/gpu_pdh.rs`：
  - 新增 `\GPU Process Memory(*)\Dedicated Usage` 与 `\GPU Process Memory(*)\Shared Usage` PDH 采样，按 PID 聚合真实专用/共享显存。
- `apps/luma-taskmgr/src/model.rs`、`apps/luma-taskmgr/src/sample.rs`：
  - 全部通过真实 Win32/NT API 采集（无占位假数据，拿不到显示 `—`）：工作集/峰值工作集/工作集增量、提交大小、页面错误/PF 增量、页面缓冲池/NP 池、I/O 读取/写入/其他次数与字节、CPU 时间/平均 CPU/周期（`QueryProcessCycleTime`）、USER/GDI 对象（`GetGuiResources`）、基础优先级、I/O 优先级/内存优先级/受保护（`NtQueryInformationProcess`）、平台 64/32 位（`IsWow64Process`）、已提升/UAC 虚拟化/完整性级别（Token 信息）、按进程 GPU/GPU 引擎/专用与共享 GPU 内存。
- `apps/luma-taskmgr/src/view.rs`、`apps/luma-taskmgr/src/window.rs`：
  - 「详细信息」页升级为 43 列超集（默认显示 15 项核心列，完整覆盖「进程」页的磁盘/GPU/电源等指标），支持全部 43 列排序与搜索过滤。
  - 列头右键「选择显示的列」在详细信息页自动按 7 个子菜单分组（基础与身份 / CPU 与电源 / 内存与页面 / I/O 与磁盘 / GPU 与图形 / 句柄与优先级 / 安全与映像），防止超屏；附带「重置列宽」。
  - 列宽拖拽与列可见性持久化至 `%LOCALAPPDATA%\LumaShell\taskmgr_columns.cfg`，启动自动恢复。
  - `Ctrl+C` 复制当前选中行全部可见列（Tab 分隔）；全部列表页接通 `LumaScrollBar` 纵向拖拽与离场收起。
  - 复核 r238 任务管理器 6 项问题在合并树中均已到位（GPU 引擎槽位切换、磁盘活动时间 `1 - Idle/Query`、GPU 视图切换文案、Npcap/Miniport 去重、应用历史磁贴更新归零）。

## 3. Alt+Tab / 缩略图悬浮预览：修复偶发不透明 + 遮挡窗口线框化 + 自证日志
- `crates/platform-win32/src/win32_impl.rs`：
  - 新增 `PeekDimState` 与 `peek_dim_window_ex`：支持对已持有 `WS_EX_LAYERED + LWA_ALPHA` 的现代窗口（如 Electron/Chromium）保存原 alpha 并安全变淡、恢复时不误剥离 `WS_EX_LAYERED`；对 UIPI 失败自动回滚 `GWL_EXSTYLE` 并返回明确原因。
  - 新增 `is_window_above_in_z_order`、`windows_overlap`、`window_overlaps_rect` 与 `apply_window_wireframe_rgn`（`SetWindowRgn` 2px 空心边框线框裁剪）；`peek_restore_window`（含 watchdog 崩溃恢复路径）同步清除窗口区域裁剪。
- `apps/shell-host/src/window_actions.rs`：
  - 新增 `peek_alpha_ready`（单窗 15ms / 批量 60ms 预算），根治此前共享 8ms 预算导致第 1~2 个慢窗口耗尽预算、后续全部窗口静默跳过的问题。
  - 新增按 HWND 的代数守卫 `mark_peek_active`，阻止异步 `luma-style-restore` 线程在快速移出再移入时误剥离新加上的 `WS_EX_LAYERED`。
  - 新增 `restore_peek_entry` 统一恢复线框区域与透明度。
- `apps/shell-host/src/main.rs`：
  - 对 Z 序在目标窗口之上且发生矩形遮挡的窗口启用 2px 线框模式（包括 per-pixel 分层窗口的纯线框兜底），切换缩略图时动态更新线框，离场/关闭/销毁时完整恢复并同步 `layered_guard`。
  - 在 `apply_dock_preview_peek` 与 `restore_dock_preview_peek` 中输出 `target: "luma::peek"` 结构化诊断日志（`peek.apply` / `peek.win.dim` / `peek.win.wireframe_only` / `peek.win.skip` / `peek.restore`）。

## 4. 验证结果
- `cargo check --target x86_64-pc-windows-gnu --offline`（`RUSTFLAGS="-D warnings"`，6 个核心 crate：`luma-ui`, `luma-taskmgr`, `luma-ui-studio`, `luma-settings`, `platform-win32`, `shell-host`）：**通过，0 warning**。
- `cargo check --target x86_64-pc-windows-gnu --offline --tests`（`RUSTFLAGS="-D warnings"`，同上 6 个 crate）：**通过，0 warning**。
- `cargo test --offline -p luma-ui --lib`：**63 passed / 0 failed**。
