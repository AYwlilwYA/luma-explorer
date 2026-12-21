# LumaShell daily-v7 r244 变更说明（含 r243 全部改进）

## r244（本轮实机反馈修复）

1. **顶栏 GPU & 磁盘 KPI 统计口径更新**
   - `apps/luma-taskmgr/src/model.rs`：为 `GpuTelemetry` 新增 `stacked_util_pct()`，将 7 个引擎（3D + Copy + Video Encode + Video Decode + Video Processing + Compute + GDI Render）利用率叠加求和并封顶 100%（仅在所有引擎分项均为 0 时退回 `util_pct`），并补充单元测试。
   - `apps/luma-taskmgr/src/view.rs`：
     - 顶栏 GPU 迷你卡片与「进程」页 GPU 列副标题改用所有真实 GPU 的 7 引擎叠加利用率之和（上限 100%）+ 专用 `gpu_stacked_chart` 曲线；性能页仍保留各引擎各自独立百分比与四分图切换。
     - 顶栏磁盘迷你卡片改为所有物理磁盘读写速率之和 + 专用 `disk_total_chart` 曲线；性能页仍按物理磁盘独立展示。

2. **GPU 列表假设备过滤、物理去重与自证日志**
   - `apps/luma-taskmgr/src/sample.rs`：
     - 新增 `virtual_or_software_gpu_reason()`，过滤 `DXGI_ADAPTER_FLAG_SOFTWARE`、`DXGI_ADAPTER_FLAG_REMOTE (0x1)`、Microsoft/空 VendorId (`0x1414` / `0`)、扩展虚拟/远程/间接显示关键词（Basic Render / IDD / VDD / Parsec / Sunshine / VMware / DisplayLink / ToDesk / RustDesk 等）及未知厂商 0 显存项。
     - 按 LUID、`PCI (VendorId, DeviceId, SubSysId, Revision)`、以及 `(VendorId, 规范化名称)` 三重去重，确保同一物理 GPU 只出现一次。
     - 新增 `tracing::info!(target: "luma::gpu", ...)` 自证日志：硬件拓扑变化时打印每个枚举到的适配器（`dxgi_idx`、`luid`、`pci_ven/dev/subsys/rev`、`flags`、`vram_mb`、`source=DXGI+PDH+NVML`、`action=kept/dropped`、`reason`）。

3. **「启动应用」页卡顿彻底根治（异步图标 + 异步注册表加载 + 耗时埋点）**
   - `crates/luma-ui/src/widgets.rs`：将 `LumaCanvas::draw_file_icon()` 改造为完全非阻塞：命中缓存直接绘制，未命中时推入全局后台工作线程 `luma-icon-loader` 执行 `SHGetFileInfoW + GetIconInfo + GetDIBits`，首帧立即绘制矢量占位图标（0 ms 阻塞 `WM_PAINT`）；新增 `poll_ready_icons()` 与 `has_pending_icons()` 供窗口在帧定时器中回填上传 D2D 位图并触发重绘。
   - `apps/luma-taskmgr/src/window.rs` & `view.rs`：
     - 将 `list_startup_apps()` 全部移至专用后台线程 `luma-startup-loader`（通过 `WM_APP + 73` 回推主线程），移除 `App::new`、`Action::Nav(Startup)`、`Action::Refresh`、`Action::StartupToggle` 中的主线程同步注册表查询。
     - 进入「启动应用」页若尚未加载完成立即渲染加载骨架屏；在 `ANIM` 定时器中轮询 `canvas.poll_ready_icons()` 逐批刷新真实图标。
     - 新增 `tracing::info!(target: "luma::startup", ...)` 耗时埋点，记录首帧绘制耗时（`first_frame_ms`）、后台注册表扫描耗时（`enum_ms`）与全部图标就绪总耗时（`total_ms`）。

4. **附带修复**
   - `apps/luma-taskmgr/src/sample.rs`：修复 Windows `IOCTL_DISK_PERFORMANCE` 在完全空闲副盘（`d_cnt == 0 && queue_depth == 0 && d_rw == 0`）下 `IdleTime` 不递增导致磁盘活动时间误报 100% 的问题；网络枚举补充按 `Description` 去重。

## 保留的 r243 全部能力
- 通用纵/横向 `LumaScrollBar`（靠近展开、离开收起、拖动不收起、减少动效瞬时切换）+ `LumaListView` 接入 + Studio 演示页 + 单测。
- 任务管理器「详细信息」页 43 列超集 + 分组「选择显示的列」菜单 + 列配置持久化 + `Ctrl+C` 复制。
- `shell-host` / `platform-win32` Alt+Tab / 缩略图悬停透明遮罩修复 + 2px 线框遮挡 + `luma::peek` 诊断日志。
