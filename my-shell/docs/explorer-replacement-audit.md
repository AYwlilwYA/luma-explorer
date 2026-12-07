# Explorer 替代验收差距 · r43 与文件底座 v0.6.0

产品基线为 `my-shell-stage-k-r43.zip`，SHA-256 `f09f64bafc18561d02dc41db506a63324633233b4628a2b93bdf6e2ed492d7a4`。同时核对 `iter91/my-shell` 本地副本。两者的宿主入口和外壳协议文件字节不同，表中引用的行为在两边均可复现。独立底座基线为本轮发布的 v0.6.0。

| 优先级 | 缺口 | 源码或现场证据 |
|---|---|---|
| P0 | 产品升级并接入文件动作 | r43 内置 `crates/file-engine` 为 0.2.0，宿主文件管理器的命令只有导航、刷新、分页、排序和 MFT 搜索。双击文件仍直接走 `open_url_or_path`。需要保留条目身份、接入 0.6 的预览、打开方式、复制移动、回收、撤销、剪贴板与拖放，并展示进度、取消和逐项结果。 |
| P0 | 接管文件夹打开与定位 | r43 的 Win+E 仍沿用系统组合键。桌面菜单的「在文件夹中显示」调用 `explorer.exe /select`，工作区目录入口直接启动 `explorer.exe`。需要将这些入口接到同一文件管理窗口，并实现定位后选中条目。 |
| P0 | 补齐稳定文件操作语义 | 当前有自有回收和同卷持久化撤销。原 Windows 回收站条目还原未覆盖。跨卷目录移动保留源卷恢复副本，缺少跨卷撤销、持久恢复或清理流程。覆盖替换、交互式解决冲突后继续及完整 ACL 与元数据保真需要实现和验收。 |
| P1 | 全卷搜索与普通权限采集 | MFT/USN 独立索引线程和已提交库只读查询已有。全卷索引仍以单个文件记录为主，G 盘实测硬链接双别名只查到一个。普通用户态持续索引缺少最小权限采集代理和部署验收。 |
| P1 | 存储提供方写入与实机互操作 | 当前本地批处理接收文件系统对象，缺少虚拟设备协议级写入。UNC、真实 MTP、云占位及跨应用拖放需要实机，现有拖放证明到 OLE 文件与文本数据。真实目标窗口的复制、移动、拒绝和上传落点需要产品验收。 |
| P1 | 原生与常用文件格式覆盖 | 当前为 ZIP 归档、权限描述符读取、预览与部分系统命令。程序化 ACL 编辑、7z／RAR、Office 原版式、HEIC／RAW、影音解码相容性和常见第三方右键命令仍有缺口。 |
| P1 | 无 Explorer 常驻模式验收 | r43 默认 `Hybrid`，协议含实验性的替换模式。看门狗允许失败恢复到 Explorer。需对默认外壳替换场景验证任务栏／托盘、系统热键、多显示器及崩溃恢复。恢复入口单独验收。 |

核查入口：[r43 文件管理 worker](../../iter91/my-shell/apps/shell-host/src/file_manager.rs) · [r43 宿主入口](../../iter91/my-shell/apps/shell-host/src/main.rs) · [r43 Win 键路由](../../iter91/my-shell/crates/shell-core/src/win_key.rs) · [r43 平台动作](../../iter91/my-shell/crates/platform-win32/src/shell_actions.rs) · [r43 外壳协议](../../iter91/my-shell/crates/shell-protocol/src/lib.rs) · [v0.6 打开契约](key-shell-file-engine-open-v1.1.md) · [v0.5 预览契约](file-engine-preview.md) · [v0.4 实机记录](file-engine-v04.md)。
