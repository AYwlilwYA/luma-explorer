# LumaShell daily-v7-r264 变更记录

## 一、建立 UI 设计与交互规范唯一真源
- 新增 **`docs/LUMA_UI_DESIGN_SPEC.md`**：固化 LumaShell 全部视觉与交互铁律——所有组件、配色、圆角、动效、悬停光效与点击反馈必须来自 `crates/luma-ui` 并与 `apps/luma-ui-studio` 保持 1:1 一致；若缺少控件，必须先在 `luma-ui` + `luma-ui-studio` 补齐再接入各应用。

## 二、修复文件管理器双栏操作按钮缺失悬停/按压反馈与标题重叠
- **`apps/luma-files/src/renderer.rs`**：
  - 将双栏标题栏全部 7 个操作按钮（左栏 `⇄ 交换` / `复制→` / `移动→`，右栏 `≠ 差异` / `≡ 同步` / `←复制` / `←移动`）由静态无反馈矩形升级为对齐 UI Studio 规范的统一交互胶囊按钮（`btn_hover_t` 平滑悬停底色、边框微亮、悬停轻微上浮与按压微沉）。
  - 修正双栏标题区域 `title_r` 预留宽度（左栏 `168 DIP`、右栏 `220 DIP`），防止 `右栏 · F:\` 与 `≠ 差异` 等按钮重叠。
- **`apps/luma-files/src/main.rs`**：
  - 为 `PaneSwap` / `PaneSync` / `PaneSelectDiff` / `PaneCopyToOther` / `PaneMoveToOther` 补全准确悬浮提示文本（避免误显示无关提示）。

## 三、验证结果
- `apps/luma-files/src/renderer.rs` 与 `main.rs` 改动段经 Windows 交叉编译确认 **0 错误、0 警告**（已移除冗余 `mut`）。
