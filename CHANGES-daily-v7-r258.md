# LumaShell Daily v7 — r258 更新说明

## 1. Luma UI 标准控件文档与全面对齐
- 新增 `crates/luma-ui/WIDGETS_GUIDE.md` 标准控件使用手册，明确 `ButtonTone::{Primary, Secondary, Tinted, Danger, Ghost}`、`draw_popup_button`、表单控件与 `RipplePool` 分层水墨规范。
- **控制中心 & Wi-Fi 快捷列表全面改用标准 `luma-ui` 按钮与下拉控件**：
  - Wi-Fi 展开卡片按钮升级为「连接 (`Primary`)」「断开 (`Secondary`)」「忘记 (`Danger`)」「其他设置 (`Secondary`)」。
  - 控制中心底部按钮升级为「Luma 设置 (`Secondary`)」「锁定屏幕 (`Secondary`) / 再次锁屏 (`Danger`)」「打开任务管理器 (`Primary`)」「隐藏/显示状态栏 (`Secondary`)」。

## 2. 控制中心全面接入标准分层水墨 (`RipplePool`)
- `ControlCenterInstance` 由旧的单点 `click_ripple` 升级为与 `luma-ui-studio` 1:1 一致的 4 层按住变白 `RipplePool`。
- 新增 `gpu_raw::cc_hit_surface_dip(...)`，按点击命中的磁贴、分段标签、底部按钮严格裁切在控件圆角内 (`RippleLayer::Top`)，空白区域走背景层 (`RippleLayer::Base`)，抬起自动释放。

## 3. Wi-Fi 弹窗体验全面重塑
- **多 Wi-Fi 网卡/网络适配器下拉菜单**：新增 `platform_win32::list_wifi_adapters()` 与 `list_wifi_networks_for_adapter(...)`；当检测到 ≥2 个 Wi-Fi 适配器时，顶部展示标准 `draw_popup_button` + 毛玻璃悬浮下拉菜单（带选中高亮与 `✓`），支持一键切换适配器并重新扫描。
- **顶栏图标化 + 刷新水墨严格裁切 + 自动刷新加载动画**：
  - 去除「刷新 / …」丑陋文字按钮，改为 `28×28` DIP 矢量旋转刷新图标按钮（`ButtonTone::Ghost`），修复 `quick_list_hit_surface_dip` 漏掉顶栏控件的问题，水墨 100% 严格限制在图标按钮圆角内。
  - Wi-Fi 弹窗打开期间每 6 秒静默自动刷新（不清空列表、不打断输入），手动/自动扫描期间顶栏刷新图标平滑旋转 + 顶栏下方展示 2px Fluent 流动光条。
- **隐藏网络 / 加密网络原地平滑展开**：点击「隐藏的网络」或需密码的 Wi-Fi 时，不再跳到顶部弹窗，而是直接在该行原地弹性放大，下方列表平滑下移，依次显露 SSID 输入框、安全协议 `draw_popup_button` 选择框（`WPA2-个人` / `WPA3-个人` / `开放网络`）、密码框、自动连接与 `Primary` 连接按钮；点击其他位置平滑收起取消。

## 4. Luma Files 复选框、QuickLook 动画与水墨卡顿修复
- **复选框固定尺寸矢量绘制**：替换列表与网格视图中受字体回退影响的 Unicode `"☑"/"☐"`，改为固定 `14×14` DIP Direct2D 矢量圆角复选框 + 白色勾选，选中时不再变大或错位。
- **空格 QuickLook 关闭动画**：新增 `closing_quicklook` 与 `close_quicklook()`，松开空格 / Esc / 点击外部关闭预览窗时平滑缩放淡出回到源图标位置。
- **动画中途减速/卡顿修复**：`TIMER_SMOOTH_SCROLL` 的 `dt` 上限提升至 `0.064s`，定时器改为 8ms + 刷新后立即 `UpdateWindow`，`repaint()` 仅在右键菜单可见时同步浮窗，避免低优先级消息拖慢动画时钟。
- **连续点击水墨卡死修复**：`RipplePool::trigger_layered` 触发新涟漪前自动释放旧的 `held` 涟漪，并为 `ClickRipple::tick` 增加 2.8s 最长按住安全超时释放；`luma-files` 双击 (`WM_LBUTTONDBLCLK`) 同步调用 `release_all()`。
