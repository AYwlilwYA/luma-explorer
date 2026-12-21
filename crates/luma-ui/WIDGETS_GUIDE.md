# Luma UI (`luma-ui`) 标准控件使用手册

所有 LumaShell 弹窗（控制中心、Wi-Fi/蓝牙快捷列表、音量、时钟）和独立应用（设置、任务管理器、文件管理器、终端）必须优先使用本库提供的现成控件，禁止手写临时方框/文字按钮替代标准控件。

## 1. 按钮 (`draw_button` / `draw_button_rounded`)
提供 5 种标准语义变体 (`ButtonTone`)，与 `luma-ui-studio` 1:1 一致：
- **`ButtonTone::Primary`**：主操作按钮（亮强调色底、深色加粗字），用于「连接」「确认」「保存」「打开任务管理器」等核心主动作。
- **`ButtonTone::Secondary`**：次操作按钮（半透明底 + 1px 边框），用于「断开」「其他设置」「Luma 设置」「锁定屏幕」「取消」等常规操作。
- **`ButtonTone::Tinted`**：浅强调色着色按钮（半透明强调色底 + 强调色字），用于次级推荐操作。
- **`ButtonTone::Danger`**：危险/破坏性操作按钮（红色柔和底 + 红色字 + 红边框），用于「忘记」「删除」「结束任务」「再次锁屏」等。
- **`ButtonTone::Ghost`**：无底色幽灵按钮（悬停时浮现轻底色），用于顶栏纯图标按钮（返回、刷新、关闭）和工具栏轻量动作。

## 2. 下拉选择与弹出菜单 (`draw_popup_button`)
- **`canvas.draw_popup_button(rect, radius, label, open, palette, hover, alpha)`**：标准 macOS/Fluent 风格圆角下拉选择器，自带展开态强调色边框、光标近场光晕与自动翻转 `▾/▴` 箭头。
- 展开菜单浮层：圆角 `12.0` 深/浅毛玻璃浮层 + `1px` 边框，选中项采用强调色柔和底色 + 右侧 `✓` 标记。用于**多网络适配器切换**、**Wi-Fi 安全协议选择**、主题/样式选择等。

## 3. 表单与输入控件
- **文本输入框**：`draw_text_field` / `draw_text_field_state`（支持焦点强调边框、占位符、选中态）。
- **开关**：`draw_toggle(rect, palette, value_01, pressed, hover, alpha)`（配合 `SpringValue` 弹性滑块）。
- **复选框**：`draw_checkbox`（固定尺寸矢量圆角框 + 矢量勾选，禁止用 Unicode `"☑"/"☐"` 字符）。
- **单选框**：`draw_radio`。
- **步进器**：`draw_stepper`。
- **分段控制器**：`draw_segmented_control` / `draw_elastic_segmented_bar`。
- **滑块**：`draw_slider`（亮度、音量、缩放等）。

## 4. 反馈、进度与数据展示
- **水墨点击反馈 (`RipplePool`)**：所有窗口统一持有 `luma_ui::RipplePool`，在 `WM_LBUTTONDOWN` 命中控件时调用 `trigger_layered(cx, cy, radius, RippleLayer::Top, rx, ry, rw, rh, corner_r)` 严格裁切在控件圆角内；命中空白背景时走 `RippleLayer::Base`；在 `WM_LBUTTONUP` / `WM_CAPTURECHANGED` / `WM_LBUTTONDBLCLK` 调用 `release_all()`。
- **进度条 / 扫描条**：`draw_progress`；后台扫描/自动刷新时在顶栏下方绘制 2px 流动光条并旋转顶栏刷新图标。
- **提示横幅 / 徽章 / 仪表环 / 曲线卡**：`draw_banner`、`draw_badge`、`draw_gauge_ring`、`draw_sparkline_card`。

## 5. 容器与玻璃材质
- **弹窗外框**：`draw_flyout_glass_shell` + `draw_anchor_seam_glow`。
- **分组玻璃卡 / 磁贴**：`draw_glass_group_card`、`draw_glass_tile`、`draw_card_rounded`。
- **无框列表项近场光晕**：`draw_borderless_proximity_glow`（纯光标跟随光辉，无悬停高亮框）。
