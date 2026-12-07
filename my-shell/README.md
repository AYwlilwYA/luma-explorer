# my-shell (M1 Workspace)

基于架构定稿 `v1.2 Final` 搭建的高性能 Windows 11 现代桌面外壳 M1 工程骨架与测试套件。

## 目录结构

- `crates/shell-protocol`：零 `windows` 依赖的公共契约（代际 `WindowId`、`DirtyFlags`、`ResyncFlags`、`OriginalShellState`、IPC 帧头）
- `crates/shell-core`：零 `windows` 依赖的状态树（`ShellState`）、幂等 Reducer、双队列防抖 `EventInbox`、三通道原子门控 `UiWaker`、三信号 `FullscreenDetector` 及 `loom` 穷举并发模型测试
- `crates/gpu-raw`：受控 `unsafe` 图形 FFI 边界（D3D11/D2D/DXGI/DComp、`CheckDeviceState`、`GetDeviceRemovedReason`、`DCompositionWaitForCompositorClock` / `BoostCompositorClock`）
- `crates/platform-win32`：受控 `unsafe` 系统 FFI 边界（`ffi_guard`、`ShellBroadcastWindow` + `UiMessageWindow` 双隐藏窗口、完整 `WindowFilter`、`OriginalShellState` 原子落盘与无损恢复、Win11 DWM Acrylic）
- `apps/shell-watchdog`：独立看门狗进程（可继承句柄监控 + 5 秒 `IsHungAppWindow` 死锁检测 + 独立 `Ctrl+Alt+Q` 紧急热键 + 双模式无损恢复）
- `apps/shell-host`：M1 `zero_bar` 原型、Per-Monitor V2 Manifest 及 Spike 验证入口

## 运行单测与并发验证（Linux / Windows 通用）

```bash
# 1. 运行全仓纯逻辑与跨平台单测
cargo test --workspace

# 2. 运行 loom 穷举并发模型测试（验证 UiWaker Clear-Before-Drain 零丢失唤醒）
RUSTFLAGS="--cfg loom" cargo test -p shell-core --test loom_waker
```

## Windows 11 本机构建与 M1 Spike 实测

```powershell
# 构建主程序与独立看门狗
cargo build -p shell-watchdog -p shell-host

# 运行 M1 zero_bar 原型（按 Ctrl+Alt+Q 由看门狗一键安全退出并还原桌面）
cargo run -p shell-host

# Spike #3: 测试 WS_EX_NOREDIRECTIONBITMAP + Acrylic + 圆角组合
cargo run -p shell-host -- --spike-backdrop

# Spike #4: 测试 DCompositionWaitForCompositorClock 亮屏/熄屏返回值
cargo run -p shell-host -- --spike-clock
```

## 核心工程规范（最高优先级）
- **优先解决问题，而不是完成任务**：任何改动以解决用户真实痛点与系统稳定性为第一准则，严禁为了「交差」或「凑功能」引入破坏系统原状的危险操作（例如禁用物理网卡接口）。
- **系统控制完全参照 Windows 10 / Windows 11 原生行为**：网络（同时呈现有线以太网与 WLAN）、蓝牙、托盘右键、开始菜单排序与文件夹行为均优先贴近 Windows 原生语义，不擅自另辟蹊径。

## 统一动效规范（r130）

- **时长**：微交互 `120–180ms`、视图切换 `180–240ms`、面板伸缩 `200–260ms`。
- **缓动**：进场 `ease-out`，退场 `ease-in`，位移采用 `cubic-bezier(0.2, 0.0, 0.0, 1.0)` 或临界阻尼弹簧（`crates/shell-core/src/anim.rs`）。
- **降级与性能**：实时遵循 `SPI_GETCLIENTAREAANIMATION` / `SPI_GETHIGHCONTRAST`（及 `LUMA_REDUCE_MOTION=1`），关闭系统动画或开启高对比度时退化为瞬时切换且不留半透明残影；所有动画按需驱动，收敛即停表，空闲 0% CPU。
- **逐控件清单**：详见 [`docs/ANIMATION_MANIFEST.md`](docs/ANIMATION_MANIFEST.md)。
