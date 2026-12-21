# LumaShell daily-v7-r262 变更记录

## 一、壳层外观与状态栏 / Dock / 开始按钮
1. **Dock 栏底光平滑渐变 + 透明度过渡**（`crates/gpu-raw/src/lib.rs`）
   - 重写 `draw_dock_bottom_uplight`：按 Dock 胶囊圆角裁剪，采用 5 段径向渐变光晕 + 底边高光丝线，结合 `smooth_hover` / `hover_lift` 连续插值透明度，消除生硬硬切。
2. **状态栏图标垂直中轴对齐**（`crates/gpu-raw/src/lib.rs`）
   - 新增矢量绘制 `draw_keyboard_icon`，替代原先偏低的 `"⌨"` 字符，使 `touch_kb` 与 Wi-Fi、音量、蓝牙等状态栏图标共享同一光学水平中心线。
3. **开始按钮改为正方形圆角 `✦` 按钮**（`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`）
   - 统一通过 `topbar_start_pill_rect_dip` 计算正方形圆角开始按钮几何与左岛安全通道，居中仅绘制 `✦` 徽标，点击与布局 1:1 对齐。

## 二、控制中心、开始菜单与时钟弹窗交互升级
4. **控制中心精简与路由修复**（`crates/gpu-raw/src/luma_popups.rs`、`apps/shell-host/src/main.rs`）
   - 移除无用的「控制 / 监视」分段切换及监视子页，左上角改为简洁「控制中心」标题。
   - 修复「前往设置调整状态栏」误跳「应用」页问题，改为正确跳转至 `luma-settings` 的「顶栏与 Dock」设置页（`settings_page::DOCK`）。
   - 修复动作/启动类磁贴（控制面板、截屏、投影、投放等）误显示「已关闭」副标题的问题；副标题为空时主标题自动垂直居中。
5. **开始菜单升级**（`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/lib.rs`）
   - 开始菜单收起状态下右键开始按钮弹出 Win+X 风格快捷菜单（终端、任务管理器、文件管理器、Luma 设置、系统设置、锁定、睡眠、重启、关机）。
   - 接入 `WaterRim` 控件级裁剪水墨光效与 `draw_proximity_reveal` 边缘光效；常用磁贴升级为 `smooth_hover` 弹簧悬停上浮/缩放标准卡片。
6. **时钟弹窗水墨修复**（`crates/gpu-raw/src/luma_popups.rs`、`apps/shell-host/src/main.rs`）
   - 移除旧的全窗 `click_ripple`，切换为 `RipplePool`（`WaterRim`），仅在被点击的日历格/导航按钮自身圆角区域内裁剪渲染，不再整窗泛白。
7. **全弹窗空白区域局部「触碰/水墨光晕」**（`crates/gpu-raw/src/luma_popups.rs`、`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`）
   - 控制中心（正常态 + 编辑态）、快捷列表、开始菜单、时钟弹窗、通知中心、音量弹窗：点击控件触发控件裁剪 `WaterRim`；点击任意空白背景区域均触发 `spawn_click_halo`（`RippleLayer::Overlay`）局部柔光光晕，不被背景遮挡也不全窗泛白。

## 三、全系统弹性过滚与文件管理器深度体验优化
8. **全界面边缘弹性过滚（Rubber-band Overscroll）**
   - 覆盖 `luma-files`（左右文件窗格与左侧导航栏）、`luma-settings`、`luma-taskmgr` 以及 `shell-host` 全部可滚动浮层（开始菜单、通知中心、托盘溢出、控制中心编辑模式、快捷列表、时钟通知列表），消除滚到顶/底边缘的生硬卡顿。
9. **文件管理器深度感知飞入方向**（`apps/luma-files/src/state.rs`、`renderer.rs`）
   - 浅目录 → 深目录：从后往前飞入（放大推进）；深目录 → 浅目录：从前往后飞入（缩小拉回）。
10. **文件管理器底部状态栏与右侧检查器空白区点击光晕**（`apps/luma-files/src/main.rs`、`renderer.rs`）
    - 修复底部状态栏与右侧「未选中项目」检查器下半区点击无水墨反馈的问题，统一通过顶层 `RipplePool` 局部光晕渲染。
11. **滚动条按住横向移开不再缩回**（`crates/luma-ui/src/scrollbar.rs`、`apps/luma-ui-studio/src/main.rs`、`apps/luma-files/src/main.rs`、`renderer.rs`）
    - `LumaScrollBar` 拖拽期间锁定展开进度 `1.0`；补齐 `luma-ui-studio` 内 `LumaListView` 滚动条拖拽与 `SetCapture`；补齐 `luma-files` 主窗格滚动条按下捕获与拖拽展开锁。
12. **文件管理器左侧导航栏三大修复**（`apps/luma-files/src/state.rs`、`renderer.rs`、`main.rs`）
    - **真实可拖拽滚动条**：补齐 `SidebarScrollbarTrack` 命中、鼠标捕获、靠近/拖拽展开锁定与实时滚动。
    - **解除目录树 4 级展开限制**：移除 `depth < 3` 硬上限（改为防死循环的 32 级保护），修正树总高度 DFS 估算与深层缩进防挤压。
    - **彻底阻断点击/悬停穿透**：侧边栏所有条目与主文件列表所有行/卡片的悬停与命中区严格裁剪至各自可视区 `[body_top, body_bottom]` / `[list_top, b]`，滚出视口隐藏在状态栏底下的文件夹不再误触。

## 四、验证结果
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu -p luma-ui -p gpu-raw -p platform-win32 -p shell-host -p luma-settings -p luma-taskmgr -p luma-ui-studio`：**0 错误、0 警告通过**。
- 单元测试：`luma-ui` **65 passed**（含新增拖拽移开不缩回单测），`gpu-raw` **34 passed**，`luma-files` 跨平台测试全部通过（含 `path_depth` 与 `d2d_recovery_tests` 9/9）。
