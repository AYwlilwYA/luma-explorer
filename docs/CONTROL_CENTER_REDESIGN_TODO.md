# 控制中心模块化重设计

**r266 本地实现，待设备验收**。共享组件见 crates/luma-ui/src/control_center.rs、control_center/view.rs，宿主入口为 apps/shell-host/src/main.rs、control_devices.rs，Studio 复用相同布局。快捷磁贴进入编辑后支持添加、移动、移除和保存。媒体卡按会话更新，亮度按显示器选择，音量与亮度分离。设备读取走后台。关闭控制中心时停止媒体轮询，时钟和通知分别开关。

按 LUMA_UI_DESIGN_SPEC.md 验收开合中断、快捷键、关闭后迟到消息、多屏亮度拖动和无设备状态。离屏测试覆盖 96/144 DPI 两套主题和六磁贴。仍需验证极窄屏滚动、键盘遍历、同型号显示器热插拔、真实音频和媒体、蓝牙与 DDC/CI。对照与风险见 [增量审查](R266_INCREMENTAL_REVIEW.md)。

## 2026-12-30 逐项交付

以下顺序优先于下方历史说明。一次只推进一项，每项分开提交，区分代码、客机交互和本人手感。未勾选均未完成。多屏工作区任务另存，等待用户启动。

- [ ] CC-01（已改代码，连续画面待验） 修复 WLAN 箭头进入二级页时整面闪烁。切换期间保持宿主和绘制表面稳定，保留列表滚动、返回与反向动画。检查顶栏上下两侧、媒体有无、短面板、快速往返和热点刷新。
- [ ] CC-02（已接入原位展开，几何和键盘测试通过，日用待验） 加号在原布局下方展开候选区。目标总高为原高的 1.5 倍，随原高度变化，限制在工作区内。上区保留尺寸、位置、状态和滚动，WLAN 仍是 1×2。下区独立滚动，支持点击添加、拖入、收起、完成和取消。
- [ ] CC-03（公共网格、Studio 示例、尺寸及空位单测完成，待宿主交互） 提取 luma-ui 通用行列网格并在 Studio 演示。按行×列标尺寸，支持 1～4 行列组合和非整行布局。小磁贴改为轻圆角方形。默认关闭自动补位，移走或删除后保留空位，开启后按顺序填空。兼容旧顺序，保留空位及尺寸，重开结果一致。
- [ ] CC-04（设备独立布局和拖动已接入，真实热插拔待验） 每台显示器亮度和音量独立成卡，默认各 1×4。沿用默认锁定，解锁后分别移动，不再捆成一组。保留媒体、静音、混音器、亮度同步、设备断连与重连。布局跟随设备身份。
- [ ] CC-05（已接入右键、拖动和重新添加，手感待验） 右键「调整」显示与右下圆角贴合的把手。拖动显示占格和行列数，支持 1×1、1×2、2×1、2×2、1×4、4×1 和三格组合。碰撞可预览，松手落位，Esc 复原。右键可直接移除，候选区可加回。设置页同步管理。
- [ ] CC-06（独立二级页与两种样式已接入，真实设备待验） 1×1 点击只进对应设备调节页，首次按下不改值。其他尺寸提供「调整显示样式」，可选线形进度和整卡填充，横向从左往右，竖向从下往上。绘制、命中、拖动与键盘读数一致，按磁贴独立保存。
- [ ] CC-07 逐项检查拖放、补位、缩放、展开收起与中途反向，统一强调色、微光和反馈。覆盖混合 DPI、窄屏、触摸、键盘、设备变化及保存失败恢复。交付注明仍需本人体验的部分。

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
