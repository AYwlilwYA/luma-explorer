# Luma 终端 V6

## 输入与标题

- 在终端正文中拖选，右键复制并清除选区。无选区时右键粘贴到点击的窗格。右键标签仍打开标签菜单。多行粘贴默认先确认，鼠标点击“粘贴”或按 Enter 执行，点击“取消”或按 Esc 放弃。按下后拖出按钮松开不会确认。单行文本直接粘贴。
- PowerShell 与 CMD 独立命令行按 Insert 切换当前窗格的插入和覆盖模式。底部显示状态，插入为竖线，覆盖为下划线。普通字符覆盖下一个字符，到行尾继续追加。Ctrl+Insert 复制，Shift+Insert 粘贴。粘贴、控制键和终端程序协议按各自的规则处理。
- 会话中还有其他进程时优先把按键交给程序。备用屏幕、应用光标或鼠标协议等模式也交由应用解释 Insert。应用决定是否支持覆盖。命令行覆盖使用 Delete 后输入的方式，依赖当前行编辑器的 Delete 行为。自定义键位、复杂组合字以及同一进程内的交互程序需单独验证。
- 标签和系统窗口标题跟随活动窗格发出的 OSC 0 或 2 标题。手动重命名优先。清空自定义标题后重新跟随。没有动态标题时显示 Shell 名称。Studio 的“Shell 专属”有多行粘贴演示，演示不会访问剪贴板。



## 设置页

打开 luma-terminal.exe，按 Ctrl+, 或在本窗口输入 luma settings。左栏分配色方案、文字与光标、启动与交互、快捷键。Tab 和 Shift+Tab 循环切页，Ctrl+1 至 4 直接切页。用方向键选择方案和调整选项。恢复默认只重置草稿。Ctrl+S 保存，Esc 取消。正在按住控件时，第一次 Esc 只取消这次按压。

luma-ui-studio.exe 的第七项「终端设置」也使用同一个面板，可用 Ctrl+, 进入。演示选项仅存在内存里。打开终端窗口才会读取个人偏好。

## 启动

把 luma-terminal.exe 和 luma.exe 放在同一个目录。双击 luma-terminal.exe 进入终端，直接输入 luma --help 查看命令。在外部 PowerShell 中，先进入解压目录再运行 .\luma.exe new-window。程序仅为新开的终端会话增加命令搜索路径，系统 PATH 和默认终端保持原样。

## 常用命令

| 命令 | 用途 |
| --- | --- |
| luma nt | 新建同类标签，等同 new-tab |
| luma nt --cmd -d "D:\项目 甲" | 在已有目录启动 CMD，也可指定 --powershell |
| luma ct | 请求关闭当前标签，等同 close-tab |
| luma nw | 新建独立窗口，等同 new-window，默认使用调用目录，支持 --cmd、--powershell、--cwd |
| luma rename-tab "前端构建" | 重命名当前标签，最多 64 个字符 |
| luma ft 2 | 切到第 2 个标签，等同 focus-tab 2 |
| luma next-tab 或 luma prev-tab | 向后或向前切换 |
| luma sp -V 或 luma sp -H | 左右或上下分屏，等同 split-pane --vertical 或 --horizontal |
| luma close-pane | 请求关闭当前窗格，单窗格时关闭标签 |
| luma settings | 打开设置 |

在 Luma 内默认定位本窗口，指令作用于执行时该窗口选中的标签。窗口编号可用 PowerShell 的 $env:LUMA_WINDOW_ID 或 CMD 的 echo %LUMA_WINDOW_ID 查看。可用 luma -w 1234 nt 指定宿主 PID，或用 luma -w 0 nt 选择同桌面最前方应答的兼容窗口。外部调用已有窗口命令且未指定编号时也按 0 处理。打开确认框、设置或编辑标题时先完成当前操作。返回码 0 表示请求已受理，关闭时仍要在界面上确认。

## 滚动历史

- 输出超过一屏后，靠近每个窗格右侧约 30 DIP 的范围，滚动条会从 4 DIP 展开到 10 DIP。按住滑块上下拖，或点轨道跳到对应位置后继续拖。位于窗口最外侧的 6 DIP 留给调整窗口大小。
- 拖出窗格仍能继续滚动，松开后停止。输入命令时回到底部。没有历史记录或程序使用备用屏幕时隐藏历史条，不干扰全屏程序处理鼠标。
- Shift+PageUp、Shift+PageDown 也可以按页查看。分屏中点击滚动条会把输入焦点切到对应窗格。

## 操作与保护

- 右键标签或 Shift+F10 展开菜单。Ctrl+Shift+R 重命名，回车保存，Esc 取消。可以选择八种标签色并重置。标签名和颜色在本次宿主存续期间保留。
- Ctrl+Shift+N 新建窗口，Ctrl+Shift+T 打开 PowerShell，Ctrl+Shift+D 打开 CMD，Ctrl+Tab 切标签，Ctrl+Shift+W 关闭当前窗格。
- Ctrl+, 打开配色、文字与光标、启动与交互、快捷键四个分类。Ctrl+S 保存，Esc 取消。默认 Campbell，另有 15 套 Windows Terminal 配色和 Luma。支持 ANSI、256 色与 24 位真彩。个别应用自行禁色时可在启动终端时指定 --force-color，--no-color 用于请求单色。
- 设置只在主动保存时写入 %LOCALAPPDATA%\LumaShell\terminal-v5.json。V6 沿用 V5 个人配置，主动保存会影响下次启动的 V5。V5 文件不存在时读取同目录的 terminal-v4.json，旧文件保持不变。启动 Shell 在新窗口生效，滚动历史在新会话生效。环境变量 LUMA_TERMINAL_HISTORY 的有效值 128 至 6000 优先。修改粘贴确认选项不会关闭退出保护。
- 窗口、标签、窗格、关闭其他标签和命令行关闭统一检查目标会话。只要 Shell 尚存，包括空闲提示符，需先继续，再点另一侧的结束并关闭。每一步默认取消。键盘每步先按 Tab 再按回车，Esc 可撤销。已退出会话直接移除。强制结束宿主、系统断电和程序自身退出不在保护范围内。
- Ctrl+Shift+F5 触发前端重建。宿主保留会话，重放最近输出，长历史、复杂全屏程序及界面布局可能无法完整还原。界面持续无响应时有独立提示，可选择恢复。请保留重要任务的独立保存方式。

## 构建

在 Windows 的 Rust MSVC 构建环境里，从源码包 my-shell 目录运行下列命令。首次构建需能获取 Cargo.lock 中的依赖，已有缓存时可追加 --offline。

```powershell
cargo build -p luma-terminal -p luma-ui-studio --release --locked
cargo test -p luma-terminal -p luma-ui -p luma-ui-studio --release --locked -- --test-threads=1 --include-ignored
cargo fmt -p luma-terminal -- --check
cargo clippy -p luma-terminal --release --locked --all-targets --no-deps -- -D warnings
```

可执行文件在 target/release。日志默认关闭，按进程传入 LUMA_TERMINAL_LOG=debug 后写标准错误。调色板来自随附许可所列 Windows Terminal，终端会话使用 Windows ConPTY、portable-pty 和本地 vt100，界面使用 Luma UI 和 Direct2D。回退可关闭 V6 后直接使用原有终端。
