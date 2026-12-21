# LumaShell daily-v7-r259 变更说明

基于 `daily-v7-r258`（已包含 r258 全部 UI 控件库规范、控制中心水墨、Wi-Fi 多网卡下拉/自动刷新/隐藏网络平滑展开、luma-files 复选框/动画修复），本版本重点根治 r257 实测暴露的 `luma-files` 秒崩与详情视图列宽截断问题。

## 1. P0 根治：`luma-files` 超大/大/中图标及平铺视图下媒体目录秒崩（`0xc0000409` / `RefCell already borrowed`）
- **根因**：`WM_PAINT` 持有 `APP` 的 `RefCell::borrow_mut()` 期间，`renderer.render()` 同步调用 `IShellItemImageFactory::GetImage`（STA COM），COM 抽取缩略图时会泵出 Windows 消息导致重入 `WM_PAINT`，再次 `borrow_mut()` 触发 `RefCell already borrowed` panic；`extern "system"` 回调在 `panic=abort` 下无法 unwind，直接以 `0xc0000409`（BEX64）终止。
- **异步 STA COM 缩略图工作线程**（`apps/luma-files/src/renderer.rs`）：
  - 新增后台专用 STA COM 线程（`ensure_thumb_worker`、`extract_shell_thumbnail_bgra`、`drain_ready_thumbnails`），`CoInitializeEx(COINIT_APARTMENTTHREADED)` 与 `IShellItemImageFactory::GetImage` 完全移出 UI 线程。
  - UI 渲染帧永不执行 COM 缩略图抽取：媒体文件首次渲染时仅入队请求，立即回退到极速 `SHGFI_USEFILEATTRIBUTES` 扩展名图标占位；后台提取完成后将预乘 BGRA 像素通过 `mpsc` 传回主线程并触发 `InvalidateRect` 刷新为真实缩略图；提取失败时自动降级保留图标，不阻塞也不崩溃。
- **全量消除 `wnd_proc` 内 `RefCell` panic 路径**（`apps/luma-files/src/main.rs`）：
  - `WM_PAINT` 及 `wnd_proc` / 回调中全部 `APP` 的 `borrow_mut()` / `borrow()`（43+ 处）替换为非 panic 的 `try_borrow_mut()` / `try_borrow()`。
  - 若 `WM_PAINT` 发生重入且借用冲突，安全调用 `ValidateRect` 并通过 `TIMER_DEFERRED_ICONS`（16ms）延迟重绘，绝不 panic/abort。

## 2. D4 彻底修复：详情视图列宽挤压让位与日期格式精简
- **两阶段列宽压缩**（`apps/luma-files/src/renderer.rs` -> `compute_details_column_widths_with_prefs`）：
  - 当历史配置中 `name` 较宽（如 `426.0`）且窗格总宽不足时，改为两阶段压缩：第一阶段先让 `name` 列按需让位，保障元数据列不跌破可读最小宽（修改/创建日期 ≥ 128、类型 ≥ 80、扩展名 ≥ 76、大小 ≥ 68、标签 ≥ 64），避免扩展名被压成「扩展…」或日期被压成「2026-12-…」。
  - 仅在极窄窗格下（`name` 已退让至下限）才进入第二阶段，平滑压缩至硬下限（`[60, 60, 48, 44, 50, 44]`），确保不溢出且 6 列完整保留。
- **Explorer 风格日期格式**（`apps/luma-files/src/main.rs` -> `fmt_st`）：
  - 去掉秒数，统一为 `YYYY/MM/DD HH:MM`，在默认与窄列宽下均可完整显示。

## 3. 验证记录
- `cargo test --offline -p luma-files d2d_recovery_tests`：8 passed / 0 failed（覆盖默认列宽、超窄窗格、长文件名让位、自定义拖拽列宽不溢出）。
- Windows 目标交叉检查（`x86_64-pc-windows-gnu`）：`apps/luma-files/src/renderer.rs` 与 `apps/luma-files/src/main.rs` 0 warning / 0 error。
