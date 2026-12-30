# 控制中心模块化重设计

**r266 本地实现，待设备验收**。共享组件见 crates/luma-ui/src/control_center.rs、control_center/view.rs，宿主入口为 apps/shell-host/src/main.rs、control_devices.rs，Studio 复用相同布局。快捷磁贴进入编辑后支持添加、移动、移除和保存。媒体卡按会话更新，亮度按显示器选择，音量与亮度分离。设备读取走后台。关闭控制中心时停止媒体轮询，时钟和通知分别开关。

按 LUMA_UI_DESIGN_SPEC.md 验收开合中断、快捷键、关闭后迟到消息、多屏亮度拖动和无设备状态。离屏测试覆盖 96/144 DPI 两套主题和六磁贴。仍需验证极窄屏滚动、键盘遍历、同型号显示器热插拔、真实音频和媒体、蓝牙与 DDC/CI。对照与风险见 [增量审查](R266_INCREMENTAL_REVIEW.md)。

## 2026-12-30 逐项交付

以下顺序优先于下方历史说明。一次只推进一项，每项分开提交，区分代码、客机交互和本人手感。未勾选均未完成。多屏工作区任务另存，等待用户启动。

- [ ] CC-01（客机已采样，主机手感待验） 修复 WLAN 箭头进入二级页时整面闪烁。切换期间保持宿主和绘制表面稳定，保留列表滚动、返回与反向动画。检查顶栏上下两侧、媒体有无、短面板、快速往返和热点刷新。
- [ ] CC-02（客机已验证宽卡保留、展开和添加，候选区拖入待验） 加号在原布局下方展开候选区。目标总高为原高的 1.5 倍，随原高度变化，限制在工作区内。上区保留尺寸、位置、状态和滚动，WLAN 仍是 1×2。下区独立滚动，支持点击添加、拖入、收起、完成和取消。
- [ ] CC-03（已验证尺寸组合、空位保留与客机拖动，补位开关待日用） 提取 luma-ui 通用行列网格并在 Studio 演示。按行×列标尺寸，支持 1～4 行列组合和非整行布局。小磁贴改为轻圆角方形。默认关闭自动补位，移走或删除后保留空位，开启后按顺序填空。兼容旧顺序，保留空位及尺寸，重开结果一致。
- [ ] CC-04（设备独立布局和拖动已接入，真实热插拔待验） 每台显示器亮度和音量独立成卡，默认各 1×4。沿用默认锁定，解锁后分别移动，不再捆成一组。保留媒体、静音、混音器、亮度同步、设备断连与重连。布局跟随设备身份。
- [ ] CC-05（客机音量已验证，设置页设备尺寸和空格投放已过单测，待交互复核） 右键「调整」显示与右下圆角贴合的把手。拖动显示占格和行列数，支持 1×1、1×2、2×1、2×2、1×4、4×1 和三格组合。碰撞可预览，松手落位，Esc 复原。右键可直接移除，候选区可加回。设置页同步管理。
- [ ] CC-06（客机音量已验证，真实亮度待验） 1×1 点击只进对应设备调节页，首次按下不改值。其他尺寸提供「调整显示样式」，可选线形进度和整卡填充，横向从左往右，竖向从下往上。绘制、命中、拖动与键盘读数一致，按磁贴独立保存。
- [ ] CC-07（窄屏和两套主题已检查，触摸与反向手感待验） 逐项检查拖放、补位、缩放、展开收起与中途反向，统一强调色、微光和反馈。覆盖混合 DPI、窄屏、触摸、键盘、设备变化及保存失败恢复。交付注明仍需本人体验的部分。

### 本轮复核与边界

- 组件在 `crates/luma-ui/src/control_center/grid.rs` 的 Board、`navigation.rs` 的 CenterNav / Gallery、`view.rs` 的 render_luma_control_center_modular 和 render_luma_control_center_edit。宿主在 `apps/shell-host/src/main.rs` 的 cc_board、live_edit_layout、control_center_wnd_proc，Studio 控制中心样例使用同一 Board。诊断沿用可关闭的输入日志 control_center 标签。
- `cargo test --offline --locked -p luma-ui control_center -- --test-threads=1`。进程环境变量 LUMA_WIC_DIR 指向本地输出目录时导出 BGRA 帧。宽度 240 DIP 的编辑按钮改为五列，覆盖 96、120、144 DPI。快捷磁贴仍限 12 项，独立设备位另计。设备优先使用系统报告的接口标识，缺失时退回显示名称或序号。
- 固定 Win10 客机，底置状态栏。点 WLAN 箭头再返回，10 张切换采样在 x=619 处均为 y=181～635 的连续面板边缘。不能排除采样间隔内的短闪。客机无真实无线和外接屏，无法确认热点扫描及双屏亮度。点铅笔和加号，WLAN 同为 168×80，面板总高受屏幕可用区限制。
- 右键将音量设为 1×1，完成后点卡片进入调节页，音量保持 67%。右键调整，拖动右下把手至 1×3，再横移一格，拖为 2×1，移除后空位保持，从加号重新添加恢复原位置。切换整卡填充，关闭再开保留。证据在 `vm-out/cc146` 的 gallery、detail2、drag3、vertical3、pool3、again3。之后扩大了二级页调节区并清除跨页点击残影，此两处尚未复跑客机。
- 后续依次验证设备标识回退及双屏、控件库任意落点、设置页设备卡管理、触摸和键盘、动画打断与保存失败。设置页为已记录设备添加尺寸选项，无记录时使用亮度默认项。控件库拖入按松手位置换算行列。最后一轮定向检查 31 项通过，见本地 .local/cc146-all.log，客机已关机并复位。保留原有独立媒体卡，尚未纳入任意网格。当前未换主机。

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

### CC08 动态磁贴与桌面密度
原网格把列宽直接当行距，372 DIP 下单行高 80 DIP，宽卡与大卡仅按高度阈值区分。编辑板只插值普通磁贴的坐标，设备和尺寸直接跳变。改为 Studio 同一 LumaReorderBoard 按稳定标识维护位置和尺寸，独立行距，横竖与大卡分别排版。沿用可关闭输入日志 control_center，仅记录尺寸与序号。

CC08 实现与复核。372 DIP 面板保留四列，行距上限 62 DIP，单行卡高 54 DIP。右键 10 种常用行列组合，手柄支持 16 种。共享 tile_grid.rs 的矩形弹簧，手动拖动时跟随指针，释放后吸附，向下扩展按行推开邻居。Studio 控制中心点击 WLAN、蓝牙可检查变形。运行 cargo test --locked --offline -j 3 -p luma-ui -p luma-ui-studio -p shell-host -- control_center tile_grid，25 项 UI、1 项宿主通过。设置进程变量 LUMA_WIC_DIR 指向已有输出目录及 LUMA_GRID_FILM=1，导出 372×426 BGRA 60 fps 共 144 帧。主机手感待验。

### CC09 编辑区与控件库
两区已在同一宿主窗口内，但分别绘制外框，网格拖动被视口裁剪，候选区用固定尺寸文字替身。取消网格的设备锁定，沿用同一编辑草稿和完成／取消，保留原尺寸、标识、样式。只在松手后提交跨区移动，损失捕获或 Esc 取消。沿用 control_center 输入日志，仅记方向和格位。

CC09 当前网格取消锁定入口。编辑模式点 ＋ 展开同窗候选区，抓住亮度或音量卡任意非把手位置拖至下方移出，拖回指定上方格位恢复。保留减号和点击添加。Esc 取消当前手势。与 CC08 相同的离屏测试命令，共 26 项通过，LUMA_WIC_DIR 另导出 drag-down 和 drag-up 两帧。未通过主机鼠标模拟交互，实际手感待本人体验。

### CC10 控件库高度动效
原实现直接把宿主窗口扩到终态再从窗口顶部揭开。底置时瞬间上移。改为保持状态栏侧边缘固定，按同一帧的进度计算显示区、主区、指针坐标和裁切。沿用 control_center 的 gallery_open / gallery_close 日志。

CC10 实现后沿用 CC08 测试命令。设置 LUMA_WIC_DIR 时对 96、120、144 DPI、顶部与底部、5 个进度点逐帧检查中轴可见上下边。几何测试补充可用高度不足与反向。26 项库测试和 1 项宿主测试通过，离屏帧在 .local/wic149。设备上窗口切换和真实手感仍待体验。
CC11 控制中心按压。原先直接传 0 或 1 给玻璃按钮，导致按下时尺寸跳变。复用逐帧弹簧，原热区不变，沿用已有弹层动画开关，无逐帧日志。
CC11 与 CC10 合并验证，控制中心玻璃按钮、普通磁贴及媒体键使用 press_progress，宿主按下时启动帧循环。验证快速松手反向与复位，保留原点击热区。
CC12 原先 12 个命令槽与设备槽共用固定偏移，候选区未将起始矩形传到上方，尺寸菜单枚举了示例。按目录分配命令槽、按用途推荐尺寸，候选区与主区交接原矩形，二级页按来源展开。沿用 control_center 日志。

### CC12 · 2026-12-30

- 命令槽位跟随 CC_CATALOG，显示器与音量另计。音量和亮度默认一行四格，右键提供横向长条、短条、竖条，其他尺寸由把手连续调整。已保存尺寸与手动空位不变。
- CenterNav 从 Gallery.cell 取得起始位置，点按、键盘和跨区拖入使用统一浮层，允许连续添加。网络页和紧凑滑条页从实际格位覆盖主面。设置、锁屏、搜索和编辑共用一行。默认布局增加勿扰，保留原配置。
- 验证覆盖 96、120、144 DPI 离屏、窄面板、下缘锚定、滑条、转场及滚动。图像位于 .local/wic156。未切日用壳，主机手感待本人确认。
