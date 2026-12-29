# 控制中心模块化重设计

**r266 本地实现，待设备验收**。共享组件见 crates/luma-ui/src/control_center.rs、control_center/view.rs，宿主入口为 apps/shell-host/src/main.rs、control_devices.rs，Studio 复用相同布局。快捷磁贴进入编辑后支持添加、移动、移除和保存。媒体卡按会话更新，亮度按显示器选择，音量与亮度分离。设备读取走后台。关闭控制中心时停止媒体轮询，时钟和通知分别开关。

按 LUMA_UI_DESIGN_SPEC.md 验收开合中断、快捷键、关闭后迟到消息、多屏亮度拖动和无设备状态。离屏测试覆盖 96/144 DPI 两套主题和六磁贴。仍需验证极窄屏滚动、键盘遍历、同型号显示器热插拔、真实音频和媒体、蓝牙与 DDC/CI。对照与风险见 [增量审查](R266_INCREMENTAL_REVIEW.md)。

## 待办 · 直接在控制中心调整布局（2026-12-29，暂缓实施）

现状核对：Studio 的磁贴板演示调用 `LumaReorderBoard::sample_control_center_customizer` 和 `draw_reorder_board`。日用控制中心编辑页由 `shell-host::build_cc_edit_visual` 经 gpu-raw 交给 `control_center/view.rs::render_luma_control_center_edit`，使用独立的预览区、候选区及拖动状态。两者同属 luma-ui，未共用磁贴重排组件。

- 在日用布局内编辑，编辑前后保留模块实际位置和尺寸。上方保留稳定的连接、媒体和亮度音量区，允许调整模块次序。下方快捷区可以增删、移动和换页。任意跨区及不同尺寸的自由布局先作为可选设计，保留一键恢复。
- 先扩展库内磁贴板支持不同跨度、真实设备状态、候选分组和溢出滚动。拖动贴住指针，邻项实时让位，放手落位，移除和添加按原位置跨区过渡。空位和减号仅编辑时出现。
- 保留 Ctrl+方向键、键盘焦点、触摸及低动效，Esc 取消、完成后保存。编辑时禁止误触设备开关。旧布局迁移不重排用户磁贴。鼠标、触摸、窄屏、缩放和双主题都要覆盖。

## Planned Redesign Goals
1. Replace the current flat Control Center panel with a modular, liquid-glass card layout aligned with LumaShell's unified interaction & animation architecture.
2. Separate quick toggles (Wi-Fi, Bluetooth, DND, Power Mode, Night Light, Airplane, etc.), live media player card, and brightness/volume sliders into clean, customizable tiles.
3. Ensure independent lifecycle from the standalone Notification Center (placed next to Control Center) and Clock/Calendar popover.
4. Keep all hardware/telemetry queries (DDC/CI monitors, Bluetooth BLE battery, Wi-Fi list, audio endpoints) strictly off the UI thread.
