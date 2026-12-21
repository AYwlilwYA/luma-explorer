# daily-v7 r246 变更说明

基于 `daily-v7 r245`（含 r243/r244/r245 全部已验改动），重构 Dock 缩略图 / Alt+Tab 悬停预览的「其他窗口遮挡」机制，并根治 r245 在 UnrealEditor 重负载下部分窗口跳过不变淡的 60ms 共享预算 bug。

## 1. 模式 A（默认）：对齐 Windows 原生 DWM 实时预览（`DwmpActivateLivePreview`）
- **`crates/platform-win32/src/win32_impl.rs`**：
  - 新增 `dwm_activate_live_preview(target_hwnd, exclude_hwnd)` / `dwm_deactivate_live_preview(exclude_hwnd)`，通过 `dwmapi.dll` 导出序号 `#113`（`DwmpActivateLivePreview`，`peekType = 3`）调用与原生 Explorer 任务栏完全一致的 DWM 合成器实时预览。
  - 新增 `set_window_excluded_from_peek(hwnd, true)`（`DWMWA_EXCLUDED_FROM_PEEK`），在 `create_dock_preview` 时标记预览卡片自身不参与隐藏。
  - 若当前系统/权限下 DWM 返回错误 `HRESULT`（如 `0x80070032` / `0x80070005`），记录精确 `hr` 到 `shell-input.log` 并自动无感回退到 `peek_hide_window_ex`（`ShowWindow(SW_HIDE)` + `IsHungAppWindow` 防阻塞 + 记录 `pid`/`orig_ex`/`GW_HWNDPREV` Z 序，退出/切换/崩溃看门狗逆序无损还原）。
  - 移除所有 `apply_window_wireframe_rgn` 线框裁剪调用：上层遮挡窗口不再画线框。
  - `restore_scoped` 看门狗恢复路径增加 `dwm_deactivate_live_preview` 与 `load_and_clear_peek_recovery_guard` 逆序恢复，确保强杀或崩溃后 100% 还原。

## 2. Luma 设置新增「预览时其他窗口」二选一配置（持久化 + 即时生效）
- **`crates/shell-protocol/src/lib.rs`**：
  - 新增 `PeekOcclusionMode::{Hide, Dim}`（`#[default] Hide`），写入 `ShellConfig::peek_occlusion_mode`（`#[serde(default)]` 兼容旧配置）。
- **`apps/luma-settings/src/win_app/panels.rs` & `navigation.rs`**：
  - 在「顶栏与任务栏 (`Bar`)」分类下复用现有 `luma-ui` `Widget::Choices` 分段控件新增 **「预览时其他窗口」**：`隐藏（推荐）` / `透明变淡`，持久化至 `shell_config.json` 并通过 `LumaShell.ReloadShellConfig` 即时生效。

## 3. 模式 B（透明变淡）加固 + 根治 r245 60ms 共享预算饿死
- **`apps/shell-host/src/window_actions.rs`**：
  - 彻底移除 `peek_alpha_ready` 的 60ms 共享总预算（r245 现场在 UnrealEditor 重负载下前 4 个窗耗光 60ms 导致剩余 9 窗全被跳过）。
  - 改为逐窗独立的 `peek_window_responsive(hwnd)`：免费 `IsHungAppWindow` + 独立 15ms `WM_NULL`（`SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT`），单窗超时只跳过该窗，绝不卡死后续候选。
  - `restore_peek_entry` 每次恢复先递增代数计数器并校验 `(hwnd, pid)`，防止窗口在预览期间关闭导致 HWND 复用误改；保留原本 `WS_EX_LAYERED` 及原 `orig_alpha`，仅清除临时添加的 `WS_EX_LAYERED` 位。
- **`crates/platform-win32/src/recovery.rs`**：
  - 扩展 `layered_recovery.json` 为结构化 `PeekRecoveryEntry { hwnd, pid, orig_ex, orig_alpha, hidden, z_prev_hwnd }`，同时兼容读取旧格式 `Vec<(isize, isize)>`。
- **`apps/shell-host/src/main.rs`**：
  - 退出预览 / 强恢复 / 销毁均采用逆序（bottom-to-top）还原，防止 Z 序错乱。
  - 180Hz `peek_alpha_spring` 仅在存在 `st.dimmed` 项时运行，隐藏模式零动画开销。
  - 将 `peek.apply` / `peek.win.skip` / `peek.restore` / `peek.force_restore` / `native_dwm_fallback` 摘要同步写入 `shell-input.log`（`[peek]` 分类，含 `budget_elapsed_ms`、`max_win_ms`、`per_window_ms`、`hr`），无需 `AttachConsole` 即可排查。

## 4. 验证结果
- 离线 Windows 交叉编译（`x86_64-pc-windows-gnu`，`RUSTFLAGS="-D warnings"`，含常规与 `--tests`）：`shell-protocol` / `platform-win32` / `luma-ui` / `luma-settings` / `shell-host` / `tray-bridge` / `luma-taskmgr` / `luma-ui-studio` **8 个 crate 全部 0 error / 0 warning**。
- 宿主机单元测试：**104 passed / 0 failed**（`luma-ui` 63、`platform-win32` 25、`shell-protocol` 8、`tray-bridge` 8），包含新增 `peek_occlusion_mode_defaults_to_hide` 与 `peek_recovery_guard_roundtrip_and_legacy_fallback`。
