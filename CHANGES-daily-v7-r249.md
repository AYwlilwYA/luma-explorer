# daily-v7 r249 变更说明

基于 `daily-v7 r248`，采用 OS 级 `SetWindowRgn` 动态区域裁剪修复 Dock 上方 22 DIP 透明溢出区对跨进程窗口（如 Notepad）的点击/悬停遮挡问题。

## 修复内容
- **`crates/platform-win32/src/win32_impl.rs`**：
  - 新增 `set_window_rect_region(hwnd, Option<(l, t, r, b)>)`，通过 `CreateRectRgn` + `SetWindowRgn(..., false)` 在系统窗口命中树层面精确裁切/恢复窗口区域，零 GDI 重绘闪烁。
- **`apps/shell-host/src/main.rs`**：
  - 为 `DockInstance` 新增 `DockRegionState::{Full, CapsuleClip { w, h, top }}` 状态追踪与幂等同步函数 `sync_dock_hit_region`：
    - **静止态**（`hovered_idx.is_none()` 且全部 `hover_springs` 均已回落至 `<= 0.02`）：将 Dock 窗口区域裁切为仅底部 `44.0` DIP 玻璃胶囊（按当前显示器 DPI 换算 `top_px = round(DOCK_OVERFLOW_TOP_DIP * scale)`），上方 22 DIP 溢出区在 OS 命中树中物理不存在，鼠标移动、悬停与点击直接穿透到任意跨进程下层窗口。
    - **悬停/回落动画态**（`hovered_idx.is_some()` 或任一 `hover_springs > 0.02`）：立即恢复整窗 66 DIP 区域（`SetWindowRgn(hwnd, None)`），保证图标向上弹出与回落弹簧动画全程零裁切、抬升图标上半部仍可点击。
  - 在 Dock 初始化、悬停切换（`update_dock_hover_targets`）、动画回落收敛（`hover_springs` tick）、重绘/尺寸变化及 DPI 变化（`render_dock_cached_index` / `render_all_docks`）全路径自动同步区域。
  - 移除 `dock_wnd_proc` 中仅对同线程生效的 `WM_NCHITTEST -> HTTRANSPARENT` 逻辑。

## 验证结果
- 离线 Windows 交叉编译（`x86_64-pc-windows-gnu`，`RUSTFLAGS="-D warnings"`，常规 + `--tests`）：9 个 crate 全部 **0 error / 0 warning**。
- 宿主机单元测试：**137 passed / 0 failed**（`gpu-raw` 33、`luma-ui` 63、`platform-win32` 25、`shell-protocol` 8、`tray-bridge` 8）。
