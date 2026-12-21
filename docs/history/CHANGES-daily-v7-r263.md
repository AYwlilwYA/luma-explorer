# LumaShell daily-v7-r263 变更记录

## 一、Dock 最大化三模式行为（不再无脑隐藏）
- **`crates/shell-protocol/src/lib.rs`、`crates/platform-win32/src/win32_impl.rs`、`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/lib.rs`、`apps/luma-settings/src/`**：
  - 新增 `DockMaximizeMode` 三档设置（在「顶栏与 Dock」设置页直接切换）：
    1. **悬浮缩小透明（默认，`float_compact`）**：不设底边工作区护栏，最大化窗口完整铺满屏幕；Dock 不隐藏，直接悬浮在上方并平滑缩小高度（约 78%）+ 降低透明度（约 62%），鼠标悬停瞬间平滑恢复满尺寸与满不透明度。
    2. **预留工作区（`reserve_work_area`）**：通过带安全护栏的 `register_bottom_appbar` 预留底边 AppBar 工作区（对齐 Windows 原生任务栏），最大化窗口停在 Dock 上方、Dock 完整常驻不遮挡内容。
    3. **最大化时隐藏（`auto_hide`）**：窗口最大化时自动收起。
  - 三种模式下，**F11 / 游戏 / 视频等真全屏**依然自动隐藏 Dock。

## 二、托盘图标与状态栏按钮悬停/点击动效重做
- **`crates/gpu-raw/src/lib.rs`、`apps/shell-host/src/main.rs`**：
  - 彻底移除托盘图标与状态栏按钮悬停时硬切出来的蓝色框，改为 `smooth_hover` 弹簧插值的柔和中性磨砂微亮 + `draw_proximity_reveal` 边缘流光。
  - 状态栏接入 `WaterRim` `RipplePool`，点击任意托盘图标或状态栏按钮时触发严格裁剪在对应圆角框内的微光 + 水墨边框填充动效，点击状态栏空白处触发局部柔光光晕。

## 三、状态栏双行日期时钟 + 真实时钟弹窗直接接入 `luma-ui` 组件
- **状态栏双行堆叠时钟**（`crates/shell-protocol/src/lib.rs`、`apps/luma-settings/src/`、`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/lib.rs`）：
  - 在「顶栏与 Dock」设置页新增 `时钟显示日期`（默认开启）、`日期显示年份`（默认开启）、`日期显示星期`（默认关闭），搭配既有 `时钟显示秒数`。
  - 开启日期时状态栏自动渲染 Windows 11 风格双行堆叠时钟（上行 `HH:MM[:SS]`，下行 `YYYY/M/D` 或 `M/D` + 可选 `周X`），并按内容动态自适应宽度不截断。
- **时钟弹窗直接复用 UI Studio 同款 `LumaClock + LumaCalendar`**（`crates/gpu-raw/src/luma_popups.rs`、`apps/shell-host/src/main.rs`）：
  - 移除老旧手写日历渲染代码，直接调用 `luma-ui` 的 `draw_clock_widget`（实时模拟表盘 + 大号数字时钟）与 `draw_calendar`（统一圆角日历选择器），完整对接上下月切换、回到今天、日期选中、滚轮切月、`WaterRim` 控件水墨与空白区触碰光晕。

## 四、全量弹窗内外安全空间核查与修复
- **`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/luma_popups.rs`、`crates/gpu-raw/src/lib.rs`**：
  - **外部安全间距**：统一所有顶栏/底栏弹窗（声音输出、隐私与实时活动、控制中心、快捷列表、时钟、通知中心、托盘溢出、监视器、通知横幅）锚定计算：底栏模式严格位于状态栏上方留出 `10 DIP` 间隙，顶栏模式严格位于状态栏下方并避让底边 Dock，左右边缘留出 `10 DIP` 安全边距。
  - **内部底部间距**：加高「隐私与实时活动」弹窗（解决第 3 行「摄像头」与底部三按钮重叠）、加高「声音输出」弹窗（给「音量合成器」与「更多声音设置」之间留出 12~14 DIP 间距），并同步加宽监视器、托盘溢出与快捷列表底栏留白。

## 五、终端与文件管理器跨窗口标签拖拽合并（含单标签窗口）
- **`luma-terminal`**（`crates/luma-ui/src/tab_bar.rs`、`apps/luma-terminal/src/merge.rs`、`bridge.rs`、`session.rs`、`terminal.rs`、`ui.rs`、`ui/window.rs`）：
  - 单标签窗口按住 Tab 拖动不再锁死，直接平滑拖移整个窗口；松手在另一终端窗口顶部标签栏时，通过 `WM_COPYDATA` + `bridge` 的 `RELEASE`/`CLAIM` 协议**无损迁移运行中的活 PTY 会话与历史输出**（支持分屏标签与自定义标题/颜色），并自动关闭原单标签窗口。
  - 多标签窗口拖出的 Tab 落到其他终端标签栏同样自动合并，落到空白桌面仍按原逻辑拆分为独立新窗。
- **`luma-files`**（`apps/luma-files/src/state.rs`、`main.rs`）：
  - 单标签窗口按住 Tab 拖动直接跟随光标移动整窗；松手在另一文件管理器窗口顶部标签栏时，通过 `WM_COPYDATA` 完整迁移左右窗格路径、双栏状态、当前视图模式与排序配置并按落点位置插入，原单标签窗口自动关闭；多标签拖出同样优先跨窗合并、空白处独立拆窗。

## 六、验证结果
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu`（`shell-protocol` / `shell-core` / `luma-ui` / `platform-win32` / `gpu-raw` / `shell-host` / `luma-settings` / `luma-taskmgr` / `luma-terminal` / `luma-ui-studio`）：**0 错误、0 警告通过**。
- 单元测试：`luma-ui` **66 passed**、`gpu-raw` **34 passed**、`luma-terminal` **6 passed**（含 3 项新增跨窗合并测试）、`luma-files` `merge_tab` **2 passed**。
