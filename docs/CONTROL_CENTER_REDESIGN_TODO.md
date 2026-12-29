# 控制中心模块化重设计

**r266 本地实现，待设备验收**。共享组件见 crates/luma-ui/src/control_center.rs、control_center/view.rs，宿主入口为 apps/shell-host/src/main.rs、control_devices.rs，Studio 复用相同布局。快捷磁贴进入编辑后支持添加、移动、移除和保存。媒体卡按会话更新，亮度按显示器选择，音量与亮度分离。设备读取走后台。关闭控制中心时停止媒体轮询，时钟和通知分别开关。

按 LUMA_UI_DESIGN_SPEC.md 验收开合中断、快捷键、关闭后迟到消息、多屏亮度拖动和无设备状态。离屏测试覆盖 96/144 DPI 两套主题和六磁贴。仍需验证极窄屏滚动、键盘遍历、同型号显示器热插拔、真实音频和媒体、蓝牙与 DDC/CI。对照与风险见 [增量审查](R266_INCREMENTAL_REVIEW.md)。

## 2026-12-29 原位编辑

- 在控制中心点铅笔，编辑模式复用日用的 \`render_luma_control_center_modular\`、\`ControlLayout\`、实时设备数据和滚动位置。点击加号才打开候选面板。返回后检查布局，完成才保存，取消和 Esc 放弃草稿。保存失败保留草稿。
- 小圆钮、宽卡、大卡按磁贴 ID 保存，默认 WLAN 与蓝牙为宽卡，其他快捷入口为小圆钮。右键可调整，Luma 设置的状态栏页亦可选。编辑中的右键仅调整草稿，不能切换真实设备。
- 编辑中点击磁贴移除，拖动或 Ctrl 加左右方向键调序。复用 UI Studio 的 \`LumaReorderBoard\` 和 \`LumaTileItem\` 弹簧，宿主维护草稿，坐标和命中由 luma-ui 提供。
- 亮度、声音、媒体默认锁定。解锁后可将滑块组切换到顶部、前两个磁贴之后或末尾，互换声音与亮度次序，将媒体卡切到另一端。多屏亮度仍成组移动。当前最多 12 项，超出可见区域滚动，未提供二维任意摆放。
- 复核时运行 \`cargo test --offline -p luma-ui control_center\`，设置进程级 \`LUMA_WIC_DIR\` 可导出 BGRA 帧。检查 96、120、144 DPI 的绘制，另用几何测试覆盖模块顺序和窄屏。仍需日用验证拖动手感、读屏和真实设备热插拔。

## Planned Redesign Goals
1. Replace the current flat Control Center panel with a modular, liquid-glass card layout aligned with LumaShell's unified interaction & animation architecture.
2. Separate quick toggles (Wi-Fi, Bluetooth, DND, Power Mode, Night Light, Airplane, etc.), live media player card, and brightness/volume sliders into clean, customizable tiles.
3. Ensure independent lifecycle from the standalone Notification Center (placed next to Control Center) and Clock/Calendar popover.
4. Keep all hardware/telemetry queries (DDC/CI monitors, Bluetooth BLE battery, Wi-Fi list, audio endpoints) strictly off the UI thread.
