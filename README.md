# Luma 桌面

面向 Windows x64 的桌面外壳，集成 Dock、状态栏、开始菜单、文件管理器、任务管理器、终端、截图和设置。支持保留 Explorer 的混合模式，以及独立桌面模式。

## 下载安装

**下载选择（Windows x64）**

- 直接体验整套桌面请下载 **Luma-Portable-x64.exe**。运行后展开到 `%LOCALAPPDATA%\LumaPortable\266.76`，打开体验入口，选择临时体验即可。展开本身不创建快捷方式和卸载记录，之后可直接从该目录运行 `Luma-Setup.exe`。退出所有相关程序后可将该版本目录移到回收站。
- 长期使用请下载 **Luma-Setup-x64.exe**，支持系统卸载。已有安装时请先退出并卸载旧版。
- 其余 EXE 为同版组件，供按需取用。部分功能依赖同目录的运行库或配套进程。无后缀版本标记的 `Luma-Setup.exe` 是组件入口，单独下载不能完成安装。校验值见 `SHA256SUMS.txt`。

从 [Releases](https://github.com/AYwlilwYA/luma-explorer/releases/latest) 下载 **Luma-Setup-x64.exe**。安装程序面向当前账户，安装后进入 15 分钟体验。首次使用建议保留 Windows 桌面登录入口。按 Ctrl+Alt+Q 退出本次接管，长期登录模式可在 Luma 设置中切回 Windows 桌面。支持从 Windows 已安装的应用卸载。

最低安装版本为 Windows 10 x64 1809。完全接管时，部分依赖系统桌面会话的应用可能无法激活。需要 Microsoft Store 等应用时可使用混合模式。测试新桌面前请保存工作。

## 本地构建

仓库根目录为唯一 Cargo 工作区。需要 PowerShell 7、Rust MSVC x64、Visual Studio C++ x64 工具和 Windows SDK，以及 Inno Setup 6.7.3。首次构建需要联网获取 Cargo.lock 锁定的依赖。

~~~powershell
pwsh -NoProfile -File ./installer/build.ps1
Get-FileHash ./dist/Luma-Setup-x64.exe
Get-Content ./dist/SHA256SUMS.txt
~~~

使用 -Compiler 可指定 ISCC.exe。已有 Cargo 缓存时可传 -Offline。打包程序校验 ConPTY、PDFium 与许可文件，编译终端交接组件和全部应用，输出安装程序、安装包 SHA-256 和文件清单。详见 dist 下的构建和安装器日志。

## 版本管理与自动构建

在根仓库使用 Git 分支和标签管理版本。main 推送、拉取请求和手动运行都会执行 [Windows 构建](https://github.com/AYwlilwYA/luma-explorer/actions/workflows/windows.yml)。发布前同步 installer/Luma.iss 的 AppVersion 和 VersionInfoVersion。推送匹配 AppVersion 的 v 标签后，构建成功才会创建 Release。请在独立的 Windows 虚拟机里验证桌面接管、安装和卸载。

- apps 存放桌面宿主和各个应用。
- crates 存放共享 UI、系统接口、文件引擎与协议。
- installer 存放构建入口、运行时校验清单和安装器脚本。
- vendor、runtime 和 docs 包含第三方组件与对应授权说明。

