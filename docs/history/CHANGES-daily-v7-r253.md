# LumaShell daily-v7 r253

## 本次改动

1. **状态栏音量改为纯图标并按等级细化图标**
   - 移除状态栏音量 `XX%` 文字，改为 26 DIP 纯图标槽位（`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/lib.rs`）。
   - 在 `crates/luma-ui/src/icons.rs` 新增 `d2d::bars_from_percent`、`d2d::draw_wifi_signal` 与 `d2d::draw_volume_level`：
     - **Wi-Fi**：按信号强度渲染圆点 + 1/2/3 条弧线（弱信号仅显示圆点 + 1 条弧线，其余弧线淡化保留轮廓）。
     - **音量**：静音/0% 为喇叭 + `×`；低音量（1–33%）为喇叭 + 1 条括号弧线；中音量（34–66%）为 2 条；高音量（67–100%）为 3 条。

2. **状态栏右侧图标无框化 & `^` 箭头固定最左端**
   - 移除 `crates/gpu-raw/src/lib.rs` 中右侧模块与溢出按钮 `^` 的常驻胶囊底色和边框，仅在悬停/按下/激活时显示反馈。
   - 移除输入法 `中` 的独立小方框，保持与输入法图标视觉一体、各自保留点击区域。
   - 调整 `compute_topbar_right_layout_v4`，将托盘折叠箭头 `^` 固定放在整个右侧图标簇最左端（更新对应单元测试 `r158_topbar_tray_order_and_cc_desktop_layout`）。

3. **弹窗与控制中心统一为 `luma-files` 同套 `luma-ui` 配色样式**
   - 更新 `crates/luma-ui/src/widgets.rs` 中的 `draw_flyout_glass_shell`、`draw_glass_group_card`、`draw_glass_tile`、`draw_glass_pill`，改用 `LumaPalette`（`window_bg`、`sidebar_bg`、`card_bg`、`card_hover`、`card_border`、`accent_soft`、`accent`、`text_on_accent`、`danger_soft`），去掉旧的半透明黑玻璃样式。

4. **精简控制中心编辑页 + 设置页联动**
   - 移除 `render_luma_control_center_edit` / `hit_test_control_center_edit` 中右侧的「状态栏预览 / 可添加到状态栏」列，保留全宽控制中心磁贴网格与可添加磁贴池。
   - 新增「前往设置调整状态栏」按钮（`ControlCenterAction::EditOpenBarSettings`），点击后关闭编辑页并跳转至 `luma-settings` 顶栏与 Dock 页。

5. **固定项设置开关与通知中心文案修复**
   - 在 `crates/shell-protocol/src/lib.rs` 新增 `clock_show_seconds: bool`（默认 `false`），并在 `apps/shell-host/src/main.rs` 接入秒数显示与 `show_notification_center` 开关（控制中心常驻不可关闭）。
   - 在 `apps/luma-settings/src/win_app/panels.rs` 与 `navigation.rs` 添加「时钟显示秒数」「显示通知中心」开关。
   - 将通知中心空状态调试文案「点击左侧按钮可随时推送新动效通知」改为正常提示「有新的系统或应用通知时会显示在这里」（`crates/luma-ui/src/notification_center.rs`）。

6. **统一状态栏与 Dock 右键菜单**
   - 在 `apps/shell-host/src/main.rs` 新增 `open_context_menu` 辅助方法，右键点击状态栏空白处或固定项（时钟/通知中心/控制中心）统一打开与 Dock 相同的 `ContextMenuMode::Dock` 右键菜单。

## 验证结果
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu --workspace --exclude luma-files --exclude key-shell-file-engine`：0 error / 0 warning。
- `cargo test --offline -p gpu-raw -p luma-ui -p luma-settings -p shell-protocol`：110/110 通过（`gpu-raw` 34/34、`luma-ui` 63/63、`luma-settings` 5/5、`shell-protocol` 8/8）。
