# LumaShell daily-v7 r251 变更记录

## 一、文件管理器性能优化（对标 Arke / RustyFiles / Yazi）
1. **目录枚举与多线程流式子目录搜索**
   - `crates/file-engine/src/browse.rs`：目录枚举回退路径升级为 `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`，单次批量拉取名称/属性/大小/时间戳，避免逐项 `stat()`。
   - `apps/luma-files/src/engine_worker.rs` + `main.rs`：子目录递归搜索升级为 `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` + 低优先级多线程（`THREAD_PRIORITY_BELOW_NORMAL`，2–4 线程）流式增量回传（`SearchResults.append`），支持 `AtomicBool` 即时取消旧搜索。
2. **SSD 并行 `CopyFile2` + 本地 `$Recycle.Bin` 快速回收站**
   - `crates/file-engine/src/operations.rs`：新增 `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceSeekPenaltyProperty`) 按盘符缓存检测 SSD/NVMe；源与目标均为 SSD 且目录文件数 ≥ 4 时启用多线程 `CopyFile2` 并行复制，HDD/网络路径自动回退串行 `CopyFileExW`。
   - `crates/file-engine/src/operations.rs`：本地固定 NTFS 卷常规非重解析点文件删除至回收站时，优先走直写 `$I` v2 元数据 + `MoveFileExW` 原子重命名至 `$R` + `SHChangeNotify` 快速路径；目录/重解析点/异常情况无缝回退 `IFileOperation`。
3. **第三方 Shell 扩展独立子进程 COM 隔离**
   - `apps/luma-files/src/shell_ext.rs` + `main.rs`：新增 `--shell-helper query <path>` 与 `--shell-helper invoke <cmd> <target>` 独立子进程模式；查询带 2.5s 超时强杀且崩溃/超时不回退进程内，防止第三方 COM DLL 拖垮或卡死 `luma-files`。

## 二、右键菜单体验修复
4. **文件管理器右键菜单行位稳定与防误触**
   - `apps/luma-files/src/renderer.rs`：第三方扩展与“正在加载系统扩展…”占位项固定追加在菜单底部（不再插入“删除/属性”上方），彻底消除内置菜单项位置跳动。
   - `apps/luma-files/src/main.rs` + `state.rs`：同一 `ctx_menu_session_id` 会话锁定悬浮菜单 `(win_x, win_y)`，扩展加载后仅向下展开或启用内部滚动，不再整体向上跳动；扩展追加后对 `CtxRunShellExt` 增加 250ms 稳定防误触保护窗。
5. **桌面与 Dock 右键菜单文字垂直居中**
   - `crates/luma-ui/src/widgets.rs`：新增 `D2dCanvas::draw_text_vcenter`（`DWRITE_PARAGRAPH_ALIGNMENT_CENTER`）。
   - `crates/gpu-raw/src/luma_popups.rs`：`render_luma_context_menu` 改用 `draw_text_vcenter`，修复右键菜单文字相对悬停胶囊与 `›` 箭头明显上移的问题。

## 三、终端（`luma-terminal`）交互与无损会话拖出
6. **顶部下拉菜单（向下箭头）平滑展开/收起动画**
   - `apps/luma-terminal/src/ui.rs` + `ui/render.rs`：新增 `menu_anim` 缓动状态，打开/关闭时平滑滑落、淡入淡出并裁切展开，同时采用 `draw_text_vcenter` 垂直居中对齐文本（自动遵循系统减弱动态效果设置）。
7. **标签页拖出：摆动挂坠视觉 + 无损活会话跨窗口交接**
   - `apps/luma-terminal/src/ui/drag_capsule.rs` + `ui.rs`：移除旧的顶部静态横幅，改为与文件管理器一致的顶层透明分层窗口摆动挂坠（跟随鼠标并随水平速度做阻尼钟摆倾角晃动）。
   - `apps/luma-terminal/src/bridge.rs` + `bridge/switch.rs` + `session.rs` + `ui.rs`：扩展 `bridge::serve` 为多视图托管架构，新增 `DETACH` 帧与 `Port::detach()`；拖出标签页时不再关闭会话或弹出“是否关闭该会话”，底层 ConPTY 进程（如正在运行的编码 Agent）保持零中断运行，新独立窗口自动接管原活会话并完整回放 512KB 屏幕/滚动历史与标签样式。

## 四、新增单元测试
- `apps/luma-files/src/state.rs`: `r251_ctx_menu_ext_click_guard_window`
- `apps/luma-files/src/shell_ext.rs`: `r251_shell_ext_entry_json_roundtrip`
- `crates/file-engine/src/operations.rs`: `r251_recycle_i_v2_header_layout`
