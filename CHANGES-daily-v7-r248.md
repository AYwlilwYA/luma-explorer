# daily-v7 r248 变更说明

基于 `daily-v7 r247`，调整 Dock 与状态栏高度（整体更纤薄），并实现 Dock 图标悬停可向上超出 Dock 胶囊边界、放大波浪效果增强。

## 改动内容
1. **状态栏与 Dock 高度减小**（`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`）：
   - 顶部状态栏（`topbar_bottom = false`）：`BAR_HEIGHT_DIP` 由 `36.0` DIP 减小至 **`30.0` DIP**（最小 24 px）。
   - 底部三岛状态栏（`topbar_bottom = true`）：`BOTTOM_BAR_H_DIP` 由 `56.0` DIP 减小至 **`44.0` DIP**，与紧凑 Dock 可见胶囊高度保持 100% 齐平。
   - 紧凑 Dock 可见胶囊高度 `COMPACT_DOCK_CAPSULE_HEIGHT_DIP` 由 `56.0` DIP 减小至 **`44.0` DIP**，槽宽由 `58.0` 调整至 `50.0` DIP、间距由 `6.0` 调整至 `5.0` DIP；详细标签模式 `DOCK_HEIGHT_DIP` 由 `48.0` 减小至 **`40.0` DIP**。
2. **图标可向上超出 Dock 胶囊边界**（`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`）：
   - 新增 `DOCK_OVERFLOW_TOP_DIP = 22.0` DIP 透明顶棚（总窗口高度 `COMPACT_DOCK_HEIGHT_DIP = 66.0` DIP = 下部 `44.0` DIP 玻璃胶囊 + 上部 `22.0` DIP 透明溢出区），放大后的图标向上弹出胶囊顶边 ~12 DIP，无裁切。
   - `dock_wnd_proc` 新增 `WM_NCHITTEST` 穿透：未悬停 Dock 时，上方 `22.0` DIP 透明溢出区返回 `HTTRANSPARENT`，完全不挡底层窗口点击；悬停图标后保持 `HTCLIENT` 以支持平滑上移交互。
   - `render_dock_styled_ex` 按 `hover_lift` 从低到高排序绘制，确保被放大的悬停图标始终绘制在最顶层、不被相邻图标遮盖。
3. **悬停放大与邻近波浪增强**（`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`）：
   - `compute_dock_visual_slots_dip` 真正按悬停进度缩放图标（修复此前图标固定 32px 未随悬停放大的问题）：基线 `30.0` DIP → 悬停峰值 **`46.8` DIP（+56%）**，并向上抬升 `16.0` DIP；高亮底框仍收束在玻璃胶囊内，视觉上呈现图标「浮出 Dock」效果。
   - `update_dock_hover_targets` 从两档（`1.0 / 0.42`）升级为三档抛物线波浪（当前 `1.0`、±1 邻项 `0.56`、±2 邻项 `0.22`）。

## 验证结果
- 离线 Windows 交叉编译（`x86_64-pc-windows-gnu`，`RUSTFLAGS="-D warnings"`，常规 + `--tests`）：`shell-protocol` / `platform-win32` / `gpu-raw` / `luma-ui` / `luma-settings` / `shell-host` / `tray-bridge` / `luma-taskmgr` / `luma-ui-studio` 9 个 crate 全部 **0 error / 0 warning**。
- 宿主机单元测试：**137 passed / 0 failed**（`gpu-raw` 33 含新增 `r248_dock_icon_overflows_capsule_and_magnifies`、`luma-ui` 63、`platform-win32` 25、`shell-protocol` 8、`tray-bridge` 8）。
