# Luma 终端 V3

关键词　终端、双窗格、会话宿主、自动恢复、挂起、历史、中文宽字符、ConPTY

## 使用

只需启动一次 luma-terminal.exe。默认打开不加载 PowerShell 配置文件的会话。--cmd 使用命令提示符，--cwd "D:\项目" 指定目录，--no-color 或 --force-color 选择颜色策略。界面和会话宿主为两个同名进程。终端仍然调用真实的命令行程序，手工关闭窗口会结束本窗口全部会话。请先保存工作。

| 操作 | 方法 |
|---|---|
| 新建 PowerShell、CMD | Ctrl+Shift+T、Ctrl+Shift+D |
| 前后切标签 | Ctrl+Tab、Ctrl+Shift+Tab。Ctrl+1 至 9 直达 |
| 左右或上下分屏 | 右上角下拉菜单，或 Alt+Shift+加号、Alt+Shift+减号。每个标签最多两个窗格 |
| 切换窗格 | 点击窗格或按 Alt+对应方向键。拖动分隔线改变比例 |
| 关闭活动窗格 | Ctrl+Shift+W。单窗格时关闭标签，标签的关闭按钮直接关闭该标签全部窗格 |
| 复制和粘贴 | Ctrl+Shift+C、Ctrl+Shift+V。多行粘贴须确认，Shift 拖动选择文字 |
| 重建界面 | 菜单选择重建界面，或 Ctrl+Shift+F5 |

## 恢复边界

- 仅标签操作失灵时，尝试 Ctrl+Shift+F5。界面线程持续不能回应探测约十几秒时，独立检测线程会提示是否重建，默认选择否。拒绝后本次持续挂起不再反复询问。能回应窗口消息的局部交互问题不一定触发提示。
- 界面进程异常退出，宿主会重建前端。30 秒内最多自动重试两次。活动命令行继续由原宿主管理。每个存续会话恢复为单独标签，原分屏布局、焦点、选区、未发送的按键及滚动位置可能丢失。只回放末尾至多 512 KiB 原始输出，超出部分及某些全屏应用的布局或颜色可能需要程序重新绘制。
- 这是同一宿主存续期内的恢复。主动关闭窗口、结束宿主、整个前端进程被挂起而无法运行检测线程、系统重启，均不能保证恢复。输出队列有界，前端长时间不消费时繁忙输出程序可能等待。
- 历史行按创建时列宽和会话数分档。118 列前四个会话约 2016 行，第五至第八个约 1008 行，后续约 504 行。可在启动程序的当前进程环境用 LUMA_TERMINAL_HISTORY 指定 128 至 6000。该上限独立于重建回放数据量。诊断 LUMA_TERMINAL_LOG=debug 输出到标准错误，默认关闭，不主动记录终端正文。

## 实现与构建

apps/luma-terminal/src/main.rs 负责入口。bridge.rs 使用父子进程继承的匿名管道，每个会话最多 24 个未消费输出包。session.rs 持有 ConPTY，terminal.rs 按时间分片解析并区分实时输出和不回送应答的恢复数据。watch.rs 执行独立消息响应检测。ui.rs、ui/window.rs、ui/panes.rs 与 ui/render.rs 负责交互和 Direct2D 绘制。本版没有引入 Windows Terminal 的 XAML 窗口或强制指定外部终端。未改变其他组件启动终端的逻辑。

vendor/vt100 来自 Cargo 缓存中校验和 054ff75fb8fa83e609e685106df4faeffdf3a735d3c74ebce97ec557d5d36fd9 对应的 0.16.2 发布包。保留 MIT 许可。仅修改 src/row.rs 和 src/grid.rs，缩窄时复用 truncate 修复被截断的双宽字形，历史行至少有八个默认空白尾格时保留逻辑宽度并释放多余容量。显式颜色、宽字和非默认属性继续保存。

在 Windows x64 Rust MSVC 环境进入 my-shell 构建。首次没有依赖缓存时先执行 cargo fetch --locked。忽略项测试会在测试用户临时目录启动自己的 CMD 和 PowerShell。发布程序为 target/release/luma-terminal.exe。

```powershell
cargo build --release --offline --locked -p luma-terminal -j2
cargo test --release --offline --locked -j2 -p luma-terminal -- --include-ignored --test-threads=1
cargo clippy --offline --locked -p luma-terminal --no-deps --all-targets -j2 -- -D warnings
cargo fmt -p luma-terminal -- --check
```
