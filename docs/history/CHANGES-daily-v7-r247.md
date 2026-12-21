# daily-v7 r247 变更说明

基于 `daily-v7 r246`，修复 NativeDwm 原生实时预览期间 LumaShell 自身壳层窗口（顶栏、Dock、桌面图标/壁纸层、托盘溢出及全部浮层）被 DWM 一并隐藏的问题。

## 修复内容
- **`crates/platform-win32/src/win32_impl.rs`**：
  - **创建即打标**：在 `create_desktop_window`（`LumaShellDesktop`）、`create_floating_bar_window`（主/副屏顶栏 `MyShellZeroBarWindow`）以及全部 11 个 `create_floating_*_window` 壳层窗口创建函数中统一设置 `DWMWA_EXCLUDED_FROM_PEEK = TRUE`，确保首帧起即免疫 DWM Live Preview 隐藏。
  - **预览前全进程兜底枚举**：新增 `exclude_current_process_windows_from_peek() -> usize`，在 `dwm_activate_live_preview` 调用 `DwmpActivateLivePreview` 前通过 `EnumWindows` + `GetCurrentProcessId()` 为当前 `shell-host` 进程的全部顶层窗口批量补打 `DWMWA_EXCLUDED_FROM_PEEK = TRUE`（覆盖热插拔重建或后续新增的任何壳层窗口）。
- **`apps/shell-host/src/main.rs`**：
  - `[peek] apply`（`shell-input.log` 与 `luma::peek` tracing）新增 `excluded_shell_hwnds=<N>` 字段，便于现场直接确认壳层排除数量。

## 验证结果
- 离线 Windows 交叉编译（`x86_64-pc-windows-gnu`，`RUSTFLAGS="-D warnings"`，常规 + `--tests`）：8 个 crate 全部 **0 error / 0 warning**。
- 宿主机单元测试：**104 passed / 0 failed**（`luma-ui` 63、`platform-win32` 25、`shell-protocol` 8、`tray-bridge` 8）。
