# LumaShell daily-v7 r254

## 一、构建阻塞修复（`crates/file-engine`）
- `crates/file-engine/src/ntfs.rs:300`：`fn wide` 改为 `pub(crate) fn wide`。
- `crates/file-engine/src/browse.rs:1,32,854`：引入 `crate::ntfs::wide` 与 `windows::core::PCWSTR`，`wide(&pattern)` 改为 `wide(pattern.as_os_str())`。
- `crates/file-engine/src/operations.rs:2-3,758,1232-1233`：改为引入 `crate::ntfs::wide`（移除 `crate::shell::wide` 避免 `E0252`），3 处 `wide(...)` 入参全部改为 `.as_os_str()`。
- 全量排查 `crates/file-engine/src/` 内所有 `wide(` 与 `PCWSTR` 调用点，无其他未导入或 `&Path`/`&PathBuf` 类型不匹配问题。

## 二、用户新反馈修复
1. **文件管理器详细信息表头列宽截断**（`apps/luma-files/src/state.rs`、`renderer.rs`）
   - 默认列宽调整为：`modified: 152.0`、`created: 152.0`、`file_type: 112.0`、`extension: 80.0`、`tag: 68.0`。
   - 表头右侧新增 `10px` 留白（大小列 `12px`），保留拖拽调宽与双击复位。
2. **关闭窗口后 Dock 预览缩略图残留**（`apps/shell-host/src/main.rs`）
   - 新增 `prune_stale_dock_preview()`，在 `sync_dock_preview_thumbs()` 中过滤已关闭/无效 `HWND`（`IsWindow`），清空对应缩略图槽位；若空则自动收起预览。
   - `render_dock_preview_internal()` 同步过滤失效 `HWND`，杜绝残留卡片继续渲染。
3. **设置页连续改动被打断**（`apps/luma-settings/src/pending_queue.rs`、`main.rs`、`win_app/panels.rs`）
   - 新增按 `(tab, displays)` 分通道的 `PendingActionQueue<Action>`：同项连续写入后写覆盖前写，不同项 FIFO 排队；当前异步 job 完成后自动继续执行下一条，不再弹出「该页正在更新，请稍后再试」。
   - 新增单元测试 `coalesces_same_key_and_queues_distinct_changes_per_lane`、`pending_change_actions_coalesce_and_drain_in_order`。
4. **右键菜单统一为 `luma-files` `LumaPalette` 样式**（`crates/gpu-raw/src/luma_popups.rs`）
   - `render_luma_context_menu` 悬停高亮改用 `palette.card_hover` + `palette.card_border_hover`，与外壳 `draw_flyout_glass_shell`、`luma-files` 保持一致。
5. **开始菜单观感统一**（`crates/gpu-raw/src/lib.rs`）
   - `draw_obsidian_panel` 改为直接使用 `LumaPalette::for_dark_mode(!light).window_bg` 实色表面，去掉旧的半透明黑玻璃渐变，与 `luma-files` / `luma-settings` / r253 弹窗统一。

## 三、历史问题修复（`apps/luma-files`）
1. **相册/图片目录崩溃（`0xc0000409`）**：新增 `compute_checked_bgra_layout` / `validate_bgra_buffer`，严格校验宽高上限（缩略图 `2048px / 16MiB`、预览 `8192px / 64MiB`）、乘法溢出、`HDC` 判空、`GetDIBits` 返回行数及 `pane.entries.get(orig_idx)` 越界访问保护。
2. **目录加载卡住 + 「正在加载目录…」与表头重叠**：新增 `compute_loading_pill_rect` 将 loading pill 移至列表内容区正中央；新增 15 秒加载超时看门狗（`TIMER_LOADING_WATCHDOG`）及 `engine_worker.rs` `catch_unwind` 异常兜底复位。
3. **盘符根命令行参数 `C:"` -> `C:\`**：在 `normalize_cli_shell_path` / `parse_initial_args_from` 入口剥离首尾引号 `trim_matches('"')`，将 `C:"` / `C:` / `c:/` 规范化为 `C:\`，并补充单元测试。

## 验证结果
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu --workspace --exclude luma-files --exclude key-shell-file-engine`：0 error / 0 warning。
- `cargo test --offline -p gpu-raw -p luma-ui -p luma-settings -p shell-protocol`：111/111 通过（`gpu-raw` 34/34、`luma-settings` 6/6、`luma-ui` 63/63、`shell-protocol` 8/8）。
- 环境限制说明：离线沙盒缺少 `key-shell-file-engine` 的 `rusqlite` 依赖，因此未能在沙盒内直接跑 `cargo build --release --offline --workspace`（未改动 `Cargo.toml`）；请你在 Windows 本机拉取 r254 后执行完整 workspace release 构建验证。
