# LumaShell Daily v7 — r257 变更记录

## 1. 快速列表弹窗（Wi-Fi / 蓝牙等）动效与交互全面重构
- **去除悬停高亮方块与矩形描边**（`crates/luma-ui/src/widgets.rs`、`crates/gpu-raw/src/luma_popups.rs`）：`draw_borderless_proximity_glow` 移除悬停矩形底色与矩形描边，仅保留随光标移动的纯径向柔和微光；仅已连接网络（`item.active == true`）显示左侧蓝色指示条与 1px 灰白色边框。
- **平滑弹簧手风琴展开（告别突兀按钮跳变与副标题篡改）**（`crates/gpu-raw/src/lib.rs`、`crates/gpu-raw/src/luma_popups.rs`、`apps/shell-host/src/main.rs`）：
  - 点击网络项不再替换副标题文字（`已保存 · WPA3 · 信号 96%` 等信息保持稳定），也不再突然把「忘记」硬切为「连接」。
  - 新增 `expand_spring` / `prev_expand_spring`，点击条目时行高由 `50 → 88 DIP` 弹簧平滑展开（顺滑推开下方条目，切换条目时旧条目同步收起），在展开抽屉内滑入淡显「连接 / 断开」与「忘记」操作栏。
- **弹簧惯性平滑滚动 + 自动淡出细滚动条**（`apps/shell-host/src/main.rs`、`crates/gpu-raw/src/luma_popups.rs`）：滚轮由硬步进改为 `scroll_spring`（`SpringValue::scroll`）物理惯性滚动 + 边界弹性回弹，并新增右侧 3px 自动淡出悬浮滚动条。
- **与 UI 预览台 100% 同款分层水墨涟漪**：快速列表接入真实 `luma_ui::RipplePool`（`WM_LBUTTONDOWN` 按点击控件/行/底栏圆角裁剪触发 `RippleLayer::Top`/`Base`，按住保持满盈水墨态，`WM_LBUTTONUP` 调用 `release_all()` 柔和消散）；同步升级 `draw_click_ripple_clipped` 为 `water_fill_brush` 羽化水墨，惠及控制中心、音量、时钟、监视器、隐私等所有壳层弹窗。

## 2. 全应用统一 UI 预览台分层水墨点击动效
- **`apps/luma-taskmgr` & `apps/luma-settings`**：移除 r255 额外叠加的 46px 圆形 `spawn_click_halo` 块，统一为 UI 预览台同款 4 层 `RipplePool`（点击控件裁剪在控件圆角内按住满盈，点击空白背景触发 `RippleLayer::Base`）。
- **`apps/luma-terminal`**：在 `ui.rs` / `window.rs` / `render.rs` 接入 `RipplePool`（标签/标题栏/菜单按钮裁剪在控件内触发 `Top`，终端区点击触发 `Base`，抬起/失焦时 `release_all()`）。
- **`apps/luma-files`**：在 `state.rs` / `main.rs` / `renderer.rs` 接入 `RipplePool`（文件行/侧边栏/工具栏/标签栏按控件圆角裁剪触发 `Top`，空白区触发 `Base`，抬起时 `release_all()`）。

## 3. D20 / D21 与 D4 遗留问题修复
- **D20 & D21（`apps/shell-host/src/main.rs`）**：将顶栏 `WM_LBUTTONUP | WM_RBUTTONUP` 中的 `ReleaseCapture()` 移至读取并 `take()` 拖拽/托盘状态之后，避免同步触发 `WM_CAPTURECHANGED` 清空 `dragged_module_moved` 与 `pressed_tray_item`，恢复状态栏模块重排持久化与托盘防抖激活兜底。
- **D4（`apps/luma-files/src/state.rs`、`main.rs`）**：新增 `DetailsColumnWidths::migrate_legacy_defaults()`，启动加载旧版 `luma-files-config.json` 时自动将过窄的旧默认列宽（`extension<=80→96`、`modified/created<=126→152`、`file_type<=92→112`）迁移到新默认值，彻底解决老配置下「扩…」与日期截断。

## 4. 验证
- `RUSTFLAGS="-D warnings" cargo check --offline --target x86_64-pc-windows-gnu --workspace --exclude luma-files --exclude key-shell-file-engine`（含 `luma-terminal` / `shell-host` / `luma-taskmgr` / `luma-settings` 等 12 个 crate）：**0 error / 0 warning**。
- `apps/luma-files` 在离线 shim 下核对非 shim 报错：**0 error / 0 warning**。
- `cargo test --offline -p luma-ui -p gpu-raw -p luma-settings -p shell-protocol -p shell-host`：**130 passed / 0 failed**。
