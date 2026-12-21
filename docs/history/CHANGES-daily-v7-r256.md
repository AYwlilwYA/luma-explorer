# LumaShell Daily v7 — r256 变更记录

## 1. 快速列表弹窗（Wi-Fi / 蓝牙 / 网络 / USB / 输入法等）视觉重设计
- **仅已连接/激活项显示边框与左侧蓝条**（`crates/gpu-raw/src/luma_popups.rs`）：`item.active == true` 时显示柔和底色、1px 灰白色圆角边框与左侧蓝色指示条，去掉悬浮时的蓝色矩形描边。
- **未连接与仅已保存网络完全无框化 + 鼠标靠近径向打光**（`crates/luma-ui/src/widgets.rs`、`crates/gpu-raw/src/luma_popups.rs`）：新增 `LumaCanvas::draw_borderless_proximity_glow`，平时完全透明无框，鼠标靠近或悬浮时以光标位置为圆心进行柔和径向光辉打光；「忘记」按钮改为无框 Ghost 样式，底部「其他设置」改为 1px 细分割线 + 无框光辉行。
- **点击全区域水墨填充效果**（`crates/luma-ui/src/widgets.rs`、`apps/shell-host/src/main.rs`）：新增 `LumaCanvas::draw_ink_fill_ripple`，点击条目/按钮/底栏时水墨涟漪从点击坐标迅速扩散并裁剪填满整个圆角区域，按住期间保持满盈水墨态、松手后柔和消散；同时将 `quick_list_wnd_proc` 的 `WM_MOUSEMOVE` 刷新阈值由 3.0 DIP 降至 1.5 DIP 使光辉跟手顺滑。

## 2. 修复快速列表滚轮滑不动且自动弹回的问题
- **根因**：`relayout_quick_list` 将 Wi-Fi / 蓝牙 / 双网络弹窗窗口固定为 `420.0` DIP 高，但 `quick_list_max_scroll_dip()` 仍用 `compute_quick_list_height_dip_items`（最高 `496.0` DIP）计算可视高度，导致 `max_scroll` 算成 `0.0`，每次向下滚轮都立刻触发 `scroll_overscroll` 越界回弹。
- **修复**（`apps/shell-host/src/main.rs`）：`quick_list_max_scroll_dip()` 对 `Wifi | Bluetooth | NetworkDual` 统一使用实际窗口高度 `420.0` DIP 计算 `list_bottom`，滚动上限与视口完全对齐。

## 3. 验证
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu --workspace --exclude luma-files --exclude key-shell-file-engine`：0 error / 0 warning。
- `cargo test --offline -p luma-ui -p gpu-raw -p shell-host`：116 passed / 0 failed（`luma-ui` 64 + `gpu-raw` 34 + `shell-host` 18）。
