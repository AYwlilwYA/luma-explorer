# 控制中心模块化重设计

**r266 本地实现，待设备验收**。共享组件见 crates/luma-ui/src/control_center.rs、control_center/view.rs，宿主入口为 apps/shell-host/src/main.rs、control_devices.rs，Studio 复用相同布局。快捷磁贴进入编辑后支持添加、移动、移除和保存。媒体卡按会话更新，亮度按显示器选择，音量与亮度分离。设备读取走后台。关闭控制中心时停止媒体轮询，时钟和通知分别开关。

按 LUMA_UI_DESIGN_SPEC.md 验收开合中断、快捷键、关闭后迟到消息、多屏亮度拖动和无设备状态。离屏测试覆盖 96/144 DPI 两套主题和六磁贴。仍需验证极窄屏滚动、键盘遍历、同型号显示器热插拔、真实音频和媒体、蓝牙与 DDC/CI。对照与风险见 [增量审查](R266_INCREMENTAL_REVIEW.md)。

## Planned Redesign Goals
1. Replace the current flat Control Center panel with a modular, liquid-glass card layout aligned with LumaShell's unified interaction & animation architecture.
2. Separate quick toggles (Wi-Fi, Bluetooth, DND, Power Mode, Night Light, Airplane, etc.), live media player card, and brightness/volume sliders into clean, customizable tiles.
3. Ensure independent lifecycle from the standalone Notification Center (placed next to Control Center) and Clock/Calendar popover.
4. Keep all hardware/telemetry queries (DDC/CI monitors, Bluetooth BLE battery, Wi-Fi list, audio endpoints) strictly off the UI thread.
