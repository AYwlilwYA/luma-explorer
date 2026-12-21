# daily-v7-r250 变更说明

基于 `daily-v7-r249`（r249 真机验收通过：439 passed / 0 failed），本次 `r250` 一次性修复 3 项问题：

## 1. 文件管理器（luma-files）：右键「属性」弹窗闪现即关
- **根因**：点击右键菜单「属性」后，`close_popup_animated` 置 `closing_ctx_menu = true` 并启动 ~100ms 菜单收起动画；紧接着 `open_custom_properties` 把 `active_popup` 切为 `PropertiesModal` 却未清 `closing_ctx_menu`。约 100ms 后 `WM_TIMER` 动画收尾无条件执行 `active_popup = ActivePopup::None`，瞬间关掉属性框（同类竞态也影响异步打开的 `OpenWithModal` 与渲染期点击命中）。
- **修复**：
  - `apps/luma-files/src/state.rs`：新增 `ActivePopup::is_animated_context_menu()`、`LumaFilesState::open_popup()`（打开弹窗时统一复位 `closing_ctx_menu = false`）、`LumaFilesState::complete_ctx_menu_close()`（仅当前仍为右键菜单态时才归 `None`，绝不误关模态框）。
  - `apps/luma-files/src/main.rs`：`open_custom_properties`、`WorkerEvent::OpenWithReady` 及其他弹窗/菜单入口统一走 `open_popup` + `sync_floating_ctx_menu`；`WM_TIMER` 收尾改为调用 `complete_ctx_menu_close()`。
  - `apps/luma-files/src/renderer.rs`：仅当 `closing_ctx_menu && active_popup.is_animated_context_menu()` 时丢弃菜单命中区，避免误吞属性框点击事件。
- **单测**：新增 `state::tests::r250_modal_opened_during_ctx_menu_close_is_not_dismissed`。

## 2. 文件管理器（luma-files）：搜索支持子文件夹递归检索
- **根因**：
  1. 在搜索框输入字符时，`sync_search_query` 仅更新 `pane.search_query` 对当前已加载的父目录一层做内存过滤，未触发后台递归搜索（此前仅按回车才派发 `WorkerCmd::Search`）。
  2. MFT / 索引守护进程目录范围过滤使用 `Path::starts_with`，在 Windows 盘符或目录大小写不一致时会漏匹配子目录。
  3. 退化目录遍历 `fallback_walk_search` 预算偏小（1500 目录 / 900ms）且未跳过重解析点（junction/symlink）。
- **修复**：
  - `apps/luma-files/src/main.rs`：新增 `TIMER_SEARCH_DEBOUNCE`（180ms 防抖），输入搜索词后自动派发 `send_search` 递归搜索子文件夹（按回车则取消防抖立即搜索）；清空搜索框时若处于搜索态则自动重载当前目录；导航或点清除按钮时同步取消防抖并复位 `search_active`。
  - `crates/file-engine/src/index.rs`、`apps/luma-files/src/engine_worker.rs`、`apps/luma-files/src/index_daemon.rs`：统一改用大小写不敏感的组件前缀匹配 `path_within_ci` / `path_starts_with_ci`；`fallback_walk_search` 改用 Unicode `to_lowercase()`、跳过重解析点防循环、预算提升至 8000 目录 / 2500ms。
- **单测**：新增 `engine_worker::r250_path_starts_with_ci_matches_subfolders_case_insensitively`。

## 3. 开始菜单电源菜单：实时读取 Windows 系统休眠能力并显示「休眠」
- **根因**：开始菜单电源菜单原先硬编码 6 项（睡眠/锁定/重启/关机/重启资源管理器/安全退出壳层），未查询系统休眠状态。
- **修复**：
  - `crates/platform-win32/src/shell_actions.rs` & `lib.rs`：新增 `is_hibernate_available()`，动态调用 `powrprof.dll!IsPwrHibernateAllowed` 检测硬件 S4 与 `hiberfil.sys` 启用状态，并尊重控制面板电源选项注册表 `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FlyoutMenuSettings\ShowHibernateOption`（显式为 `0` 时隐藏，其余情况随系统启用状态显示）；`execute_power_action("hibernate")` 调用 `shutdown.exe /h` 执行休眠。
  - `crates/gpu-raw/src/lib.rs`：新增 `Sm2PowerAction` 与 `sm2_power_menu_actions(show_hibernate)`，`compute_sm2_power_menu_dip`、`hit_test_start_menu_v2_full`、`render_start_menu_v2` 动态按 6 项或 7 项布局并在「睡眠」下方展示「休眠」。
  - `apps/shell-host/src/main.rs`：`LauncherWindow` 记录 `power_hibernate_available` 并在每次点击电源按钮展开菜单时实时刷新系统休眠状态，点击「休眠」直接触发 `execute_power_action("hibernate")`。
- **单测**：新增 `gpu-raw` `icon_cache_tests::r250_sm2_power_menu_respects_hibernate_capability`。

## 验证记录
- Windows 交叉编译 `RUSTFLAGS="-D warnings" cargo check --target x86_64-pc-windows-gnu --offline --tests`（9 个离线可编译 crate：`shell-protocol`、`platform-win32`、`gpu-raw`、`luma-ui`、`luma-settings`、`shell-host`、`tray-bridge`、`luma-taskmgr`、`luma-ui-studio`）：0 error / 0 warning。
- `luma-files` 改动文件交叉检查（`RUSTFLAGS="-D warnings"`）：0 error / 0 warning。
- 宿主机单测：新增 3 项 `r250_*` 单测全部通过（Windows 全量单测预期 442 passed / 0 failed）。
