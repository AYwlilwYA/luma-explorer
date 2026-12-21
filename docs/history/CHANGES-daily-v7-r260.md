# LumaShell daily-v7-r260 变更说明

基于 `daily-v7-r259`（已包含 r259 `luma-files` 超大图标秒崩根治与 D4 列宽修复，以及 r258 全部改动），本版本针对控制中心视觉、边框水墨与二级子页过渡完成三项重构：

## 1. 控制中心直接对齐 `luma-ui-studio` 现成 2 列动效卡片组件
- **2 列 Studio 磁贴卡片**（`crates/gpu-raw/src/lib.rs`, `crates/gpu-raw/src/luma_popups.rs`, `apps/shell-host/src/main.rs`）：
  - 将原 3 列小方块替换为与 `luma-ui-studio` 一致的 **2 列圆角卡片（高 52 DIP、间距 10 DIP）**，左侧直接复用 `luma_ui::icons::d2d` 矢量动效图标（`draw_wifi_icon` / `draw_bluetooth_icon` / `draw_focus_moon_icon` / `draw_sun_icon` 等），右侧卡片内直接显示加粗标题 + 实时状态副标题（如当前 Wi-Fi SSID、已连接蓝牙设备、暖色中/节电中/浅深色状态）。
  - 顶部搜索/编辑按钮与底部设置/锁屏按钮全部统一使用 `luma_ui::draw_button_rounded`，磁贴与滑块分组卡片接入 `draw_proximity_reveal` 光标邻近边框高光。

## 2. 彻底接入 `WaterRim` 边框水墨并根治「点一下全屏变白」
- **根因**：此前 `cc_hit_surface_dip` 仍沿用旧版 3 列坐标且缺失多处按钮/卡片，导致点击大部分区域均未命中，继而回退到 `RippleLayer::Base` 全窗矩形 `(0, 0, w, h)` 铺满整个控制中心；同时 `RipplePool` 默认使用 `AdaptiveWater` 而非 `WaterRim`（边框水墨）。
- **修复**：
  - `ControlCenterInstance` 与 `QuickListPopupInstance` 的 `RipplePool` 统一启用 `ClickEffectStyle::WaterRim`（水波到达控件边缘后触发圆角边框泛光）。
  - 重写 `cc_hit_surface_dip` 与最新 2 列磁贴、顶部切换/搜索/编辑、滑块分组卡、底部按钮、监视页卡片/开关/按钮及媒体卡片 1:1 严格对齐。
  - 移除控制中心与快速列表点击空白背景时向整个窗口投放 `RippleLayer::Base` 的回退逻辑，水墨严格裁剪在被点击的单个控件/卡片边框内。

## 3. 控制中心二级菜单原地平滑展开（100% 复用 Wi-Fi 界面，不下去再上来）
- **同一毛玻璃容器内原地过渡**（`ControlCenterSubpageVisual` + `render_luma_quick_list_content`）：
  - 点击 Wi-Fi / 蓝牙 / 以太网 / USB / 投影 / 投屏 / 辅助功能磁贴右侧 `>` 箭头时，不再关闭控制中心再弹出独立窗口（彻底消除「下去再上来」）。
  - 复用与独立 Wi-Fi 快捷列表完全相同的 `render_luma_quick_list_content` 渲染管线（顶部返回箭头、旋转矢量刷新图标、主开关、2px Fluent 扫描光条、多网卡下拉菜单、平滑展开的隐藏网络/密码输入表单、已连接蓝条与滚动条）以及全部鼠标/滚轮/键盘/自动刷新事件逻辑。
  - **共享元素标题平滑上移**：点击磁贴箭头瞬间记录该磁贴标题坐标，展开过程（`subpage_spring` `0 → 1`）中「Wi-Fi」标题文字从磁贴原位沿平滑曲线直接滑移至子页顶部标题栏，控制中心主内容淡出下移，容器高度平滑变形；点击 `←` 返回时反向平滑滑回原磁贴位。

## 4. 验证记录
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu -p luma-ui -p gpu-raw -p shell-host`：0 error / 0 warning。
- `cargo test --offline -p gpu-raw --no-fail-fast`：34 passed / 0 failed。
