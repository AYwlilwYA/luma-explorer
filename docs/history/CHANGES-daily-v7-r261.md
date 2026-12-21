# LumaShell daily-v7-r261 变更说明

基于 `daily-v7-r260` 修复控制中心二级子页高度塌陷、无法滚动、底部按钮缺失以及 `luma-files` 残留 warning：

## 1. 控制中心二级子页保持容器高度一致 + 完整显示「其他设置」与全部列表项
- **`relayout_control_center_window_lerp`**（`apps/shell-host/src/main.rs`）：
  - 移除展开二级子页时按当前条数重算收缩高度的逻辑，始终保持与控制中心主页一致的高度（`540 DIP`），切换 Wi-Fi / 蓝牙 / 投影 / 投屏子页时容器不再突然缩成小块。
  - 保持完整 `540 DIP` 高度后，列表视口与底部「其他设置」按钮（`foot_top = height_dip - pad - 30`）与点击命中 1:1 对齐，内容与底部按钮完整显示。

## 2. 修复控制中心二级子页无法滚轮滑动与键盘输入
- **`WM_MOUSEWHEEL` / `WM_CHAR` / `VK_ESCAPE`**（`apps/shell-host/src/main.rs`）：
  - 解除仅在 `ql.visible == true` 时处理滚轮与字符输入的限制，控制中心内嵌子页（`cc.visible && cc.subpage_active`）下可正常平滑滚轮滑动列表、输入 Wi-Fi 密码/隐藏网络名称，按 `Esc` 直接平滑退回控制中心主页。
- **`quick_list_max_scroll_dip`**：
  - 内嵌于控制中心时按控制中心实际表面高度（`540 DIP`）计算最大滚动距离，避免按独立弹窗 `420 DIP` 算错滚动范围。

## 3. 清理 `luma-files` 残留 `dead_code` warning（回到全仓 0 warning）
- 删除 `apps/luma-files/src/renderer.rs` 中改异步缩略图后不再使用的 `hbitmap_to_d2d_bitmap`。

## 4. 验证记录
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu -p luma-ui -p gpu-raw -p shell-host`：0 error / 0 warning。
- `cargo test --offline -p luma-files d2d_recovery_tests`：8 passed / 0 failed。
