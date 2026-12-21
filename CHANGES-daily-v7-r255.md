# LumaShell daily-v7 r255

## 一、构建阻塞修复（`apps/luma-terminal`）
- `apps/luma-terminal/src/ui.rs:4`：引入 `crate::session::Session`，修复第 740 行 `Session::bridge_id` `E0433`。
- `apps/luma-terminal/src/ui/drag_capsule.rs:357`：`text_w.as_wide()` 改为 `&*text_w`（`HSTRING: Deref<Target = [u16]>`），修复 `E0599`。
- `apps/luma-terminal/src/bridge.rs:520, 537`：在可变借用 `views` 前计算 `is_single_view = views.len() == 1`，修复 `E0502`。
- `apps/luma-terminal/src/bridge.rs`：替换 4 处已弃用的 `AtomicUsize::fetch_update` 为 `try_update`，并移除 4 处多余 `mut`，达成 `luma-terminal` 0 error / 0 warning。

## 二、用户反馈 D4 / D9–D21 修复
- **D4 Windows 属性系统列选择面板（`apps/luma-files`）**：
  - 默认 `extension` 列宽提升至 `96.0`（不再截断为「扩...」）。
  - 新增 `property_columns.rs`（132 项 `System.*` 属性目录 + `IShellFolder2::MapColumnToSCID` / `GetDetailsOf` / `StrRetToBufW` + `propsys.dll` `PSGetPropertyKeyFromName` 查询引擎），列头右键新增「⋯ 更多列…」打开可搜索勾选的 `ColumnChooserModal`，支持多列横向滚动与列宽拖拽持久化。
- **D9 右键菜单悬停动画消失（`crates/gpu-raw`、`apps/shell-host`）**：`render_luma_context_menu` 早退阈值降至 `0.05`，初始 `open_spring.value` 升至 `0.16`，新增 180ms 弹出防抖守卫与 `!closing` 悬停保护。
- **D10 桌面右键二级菜单被遮挡（`apps/shell-host`）**：`open_cascading_submenu` 每次显示/重定位显式调用 `SetWindowPos(..., HWND_TOPMOST, ..., SWP_SHOWWINDOW | SWP_NOACTIVATE)`；主菜单统一改走 `reposition_shell_window_topmost`。
- **D11 任务管理器主题联动 + 共享点击光晕（`crates/luma-ui`、`apps/luma-taskmgr`、`apps/luma-settings`）**：
  - `crates/luma-ui` 新增导出 `spawn_click_halo` 与 `draw_click_halos`。
  - `luma-taskmgr` 启动同步 `%APPDATA%\LumaShell\config.json` `theme_mode`（并监听 `LumaShell.ReloadShellConfig` / `WM_SETTINGCHANGE` 实时切换），并在 `WM_LBUTTONDOWN` 接入点击光晕。
  - `luma-settings` 在 `WM_LBUTTONDOWN` 及弹层点击接入同一套点击光晕。
- **D12 设置窗口自绘顶栏（`apps/luma-settings`、`crates/luma-ui`）**：采用无边框 `WM_NCCALCSIZE` + `WM_NCHITTEST` + `LumaTitleBar`（图标 +「Luma 设置」+ 最小化/最大化/关闭），与 `luma-files` 观感一致。
- **D13 Dock 选中态改为从底部向上打光（`crates/gpu-raw`）**：新增 `draw_dock_bottom_uplight` 底部径向渐变光晕，移除环绕图标的圆角描边方块，兼容 r248 图标上浮与放大。
- **D14 tab 栏拖出悬垂胶囊漂移方向相反（`apps/luma-terminal`、`apps/luma-files`）**：修正 Direct2D `+Y` 向下坐标系下摆动角度符号与 DPI 换算，右拖时胶囊底部自然向左滞后摆动。
- **D15 右上角「三个点」与「详细信息/视图」菜单动画（`apps/luma-files`）**：为 `ViewMenu`、`SortMenu`、`MoreMenu`、`ColumnMenu` 接入 `ctx_menu_anim` 弹簧缩放渐显动画。
- **D16 「此电脑」不显示文件列表表头（`apps/luma-files`）**：新增 `FolderTemplate::Devices` 匹配 `shell:ThisPc` / 此电脑 CLSID，门控 Details 表头渲染。
- **D17 文件夹右键 Shell 扩展预加载（`apps/luma-files`）**：`LIVE_CTX_TTL_OK_SECS = 60` + 按类别（目录/背景/扩展名）TTL 缓存 + `--shell-helper warmup` 空闲预热 + 目录加载完成异步预取。
- **D18 文件夹预估大小预加载与开关（`apps/luma-files`）**：恢复目录大小后台计算与路径回退匹配，新增配置开关 `preload_folder_sizes`（默认 `true`，设置弹窗常规页可关闭）。
- **D19 右键菜单焦点与外部点击关闭（`apps/shell-host`）**：新增 `WH_MOUSE_LL` 外部点击监听、主/子菜单联合命中判断与 `WM_ACTIVATE` / `WM_KILLFOCUS` / `WM_CAPTURECHANGED` 兜底，点击外部同步关闭主菜单和级联子菜单。
- **D20 状态栏图标拖拽重排与持久化（`apps/shell-host`）**：支持可移动系统模块（排除固定项 `clock`、`notif`、`control_center`、`ime`、`ime_mode`）在状态栏左键拖拽排序并实时持久化到 `config.topbar_modules`。
- **D21 托盘图标左右键修复（`apps/shell-host`、`crates/gpu-raw`）**：放宽 `hit_test_topbar_controls_v4` 纵横向容差、统一 `priv_w = 0.0`、补全 `WM_RBUTTONDOWN`/`WM_LBUTTONDBLCLK`/`WM_MBUTTONUP`、增加 `pressed_tray_item` 按下缓存与 `dispatch_tray_activate` 统一派发，且仅在真正拖入溢出区时消费松手事件。

## 验证结果
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu --workspace --exclude luma-files --exclude key-shell-file-engine`（**含 `luma-terminal` 在内共 12 个 crate**）：**0 error / 0 warning**。
- `cargo test --offline -p gpu-raw -p luma-ui -p luma-settings -p shell-protocol -p shell-host`：**130/130 通过**（`gpu-raw` 34、`luma-ui` 64、`luma-settings` 6、`shell-protocol` 8、`shell-host` 18）。
- `apps/luma-files`：`property_columns.rs`、`renderer.rs`、`state.rs`、`config.rs`、`shell_ext.rs` 及 `main.rs` 新增代码在 `x86_64-pc-windows-gnu` 检查下 0 真实错误，主机侧新增 11 项单元测试全部通过（共 73 passed）。
