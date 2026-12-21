# CHANGES daily-v7 r242

基座：`luma-daily-v7-taskmgr-merged-src-20261216.zip`（daily-v7 全树 + 已合入 r241 任务管理器；未改动 `crates/luma-ui/src/dialog.rs`、`crates/luma-ui/src/icons.rs` 及任何 daily-v7 独有模块）。

## 变更文件清单（共 10 个源码文件）

### 一、终端（`apps/luma-terminal`，6 个文件）
1. `apps/luma-terminal/src/commands.rs`
   - 新增 `launch_window_at(cmd, cwd, pos)`（`launch_window` 委托调用），支持传 `--pos X,Y` 启动独立 `luma-terminal.exe` 宿主+视图进程。
2. `apps/luma-terminal/src/main.rs`
   - 解析 `--pos X,Y` 命令行参数并传给 `ui::run(shell, cwd, pos)`（由 `delegation::view_command` 自动透传到 `--luma-view`）。
3. `apps/luma-terminal/src/ui/window.rs`
   - `run(shell, cwd, pos)` 在无热切换 `snapshot` 时按 `MonitorFromPoint` 将 `--pos` 夹紧在目标显示器工作区内定位窗口（不影响 `handoff::Snapshot::position`）。
   - `WM_LBUTTONUP | WM_CAPTURECHANGED` 区分提交（`release(true)`）与取消（`release(false)`），避免焦点丢失误触发拆窗；`WM_MOUSEMOVE` 在叠层态调用 `a.tab_hover(x, y)` 驱动输入框右键菜单悬停。
4. `apps/luma-terminal/src/ui.rs`
   - `release(commit_detach)` 接入 `self.tabs.take_detached_on_pointer_up()`，新增 `detach_tab_to_new_process(idx)` 按 `GetCursorPos` 物理屏幕坐标调用 `commands::launch_window_at` 拉起独立进程并关闭源标签页。
   - `right_click` 在重命名弹窗打开时改为转发给 `self.tab_right_click(x, y)`。
5. `apps/luma-terminal/src/ui/render.rs`
   - `self.tabs.drag_detached` 为真时，在视口顶部居中绘制「松开以独立进程窗口打开」悬浮胶囊。
6. `apps/luma-terminal/src/ui/tab_menu.rs`
   - `Overlay::Rename` 新增 `ctx_menu: LumaMenu`，右键输入框弹出 `edit.context_menu_items("rename_tf", has_clip)`（剪切/复制/粘贴/删除/全选），补齐点击执行、悬停跟踪、动画步进、`Esc` 优先收起菜单与顶层绘制。

### 二、设置（`apps/luma-settings`，4 个文件）
7. `apps/luma-settings/src/sys_backend.rs`
   - 新增 Win32 `CF_UNICODETEXT` 剪贴板写入 `pub fn copy(text: &str) -> bool`（与现有 `paste()` 配对）。
8. `apps/luma-settings/src/main.rs`
   - `AppState` 新增 `search_menu: LumaMenu`；处理 `WM_RBUTTONUP`（右键搜索框聚焦并调用 `self.search.context_menu_items("settings_search", has_clip)` 弹出菜单），并接入 `WM_MOUSEMOVE` / `WM_LBUTTONDOWN` / `WM_ACTIVATE` / `WM_KILLFOCUS` / `any_animating` / `tick_animations`。
9. `apps/luma-settings/src/win_app/panels.rs`
   - 补齐搜索框 `Ctrl+C` / `Ctrl+X` 快捷键；抽离 `sync_search_text_change` 并新增 `handle_search_menu_action` 处理右键菜单 5 项编辑操作；`Esc` 优先关闭搜索右键菜单。
10. `apps/luma-settings/src/win_app/view.rs`
    - `render()` 尾声在顶层绘制 `c.draw_luma_menu(&self.search_menu, 10.0, &p)`。

### 三、任务管理器（r238 六项问题核查结果）
- 本基座合入的 `apps/luma-taskmgr` 已完整包含 r240/r241 修复：GPU 引擎下拉 `with_title_dropdown(true)` + 菜单点击命中、磁盘 `active_pct = 100% - ΔIdle/ΔQuery`、顶栏与性能页同源、切换视图按钮文案（`切换为总体视图` / `切换为分引擎四图`）、网络适配器 `if_index` + Npcap/Miniport 过滤去重、应用历史移除假 `99` 占位值，本次无需重复改动。
