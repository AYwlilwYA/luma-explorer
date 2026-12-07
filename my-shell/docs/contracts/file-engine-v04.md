# 文件管理底座 v0.4.0

集成路径为 `my-shell/crates/file-engine`，宿主通过 `file-engine` 依赖别名引用包 `key-shell-file-engine`。本版附带原字节的 `key-shell-file-engine-v1.md`，SHA-256 为 `4f03d51d489322133da267b24f447da35709e6db159c2ea52fc0974455f63b11`。本文补充 Rust API 和验收结果。回退包为 `key-shell-file-engine-v0.3.0.zip`。

## 文件操作与进度

- 产品恢复路径使用 `file_batch` 的 `FileAction::Trash`。宿主提供同卷、由应用管理的现有目录作为回收保管目录。底座用 Win32 同卷移动把条目放入保管目录，防止覆盖并返回撤销令牌。宿主用 `save_undo` 保存令牌，调用 `undo_history` 载入记录，再用 `apply_saved_undo` 恢复。保存属于单独调用，操作完成后到保存成功前的进程退出仍需从保管目录核对。现有 Windows 回收站的 `FileAction::Restore` 返回 `Unsupported`，正式代码已移除系统 `undelete` 调用。文件操作进度由宿主读取 `FileBatch::progress` 后展示。
- 持久撤销覆盖返回同卷移动令牌的改名、移动及应用回收。重开底座可恢复，重放前再次验证文件身份。发现原路径冲突可排除冲突后重试。若进程在已认领撤销之后异常中断，历史状态显示 `NeedsInspection`，宿主应显示该状态供核对。日志文件需存放在宿主自己的受保护数据目录中。操作诊断继续使用 `tracing`。
- 跨卷普通目录移动先在目标卷暂存副本，再将源目录移到源卷的恢复位置，最后发布目标目录。成功返回的 `retained_source` 是仍可恢复的原目录。提交异常时 `MoveInterrupted` 会尽可能给出保留路径。此功能仍需宿主管理保留副本，跨卷撤销、重启后的清理流程及 ACL 等完整元数据复制尚未覆盖。

## 接入跨窗拖放

| 源端模式 | 给接收窗口的数据 |
|---|---|
| `DragMode::Files` | 普通文件和目录通过 OLE 文件列表，由目标决定接受的文件、类型及拖放效果。`start_drag` 沿用该默认模式。 |
| `DragMode::Paths` | `CF_UNICODETEXT` 路径文本，多选时每行一条。 |
| `DragMode::FilesAndPaths` | 两种格式同时可用。接收窗口自行选择。 |

宿主用 `start_drag_with_mode` 发起实际拖放并提供 `IDropSource`。传统文件模式在宿主授权时可协商复制、移动和链接。包含路径文本的模式仅协商复制。`with_drag_data` 供宿主接入自己的 OLE 拖拽生命周期。路径文本会暴露完整本地路径，默认保留纯文件模式。

自己产品的输入框、文件列表和上传控件由目标 UI 识别落点与接收预期的数据。对外部应用，接收方选择向 OLE 数据对象请求的格式。浏览器的文件输入或拖放区可以接收文件，提交由目标网页控制。MTP 等虚拟条目的拖出取决于提供方，虚拟文件内容流及写入能力需单独验收。

## 验收记录

| 范围 | 结果 |
|---|---|
| 应用回收、持久化恢复 | Windows 探针通过。关闭后重开 `Browser` 从 SQLite 取出撤销并恢复原文件，Windows 回收站旧条目恢复返回 `Unsupported`。 |
| 跨卷目录移动 | F→G 实测通过，核对了目标树和源卷恢复副本。 |
| 拖放 | 实测 OLE 接收端用 `QueryGetData`、`GetData` 读取三种模式的真实文件列表和 Unicode 路径。尚未用真实外部窗口手势验证。 |
| NTFS 搜索 | G 盘建库 19.710 秒，USN 改名可见 154 毫秒，重启补录 155 毫秒。已提交索引的只读路径与大小查询通过。测试进程有管理员令牌，普通账号的安全持续采集代理尚未实现。 |
| 全卷硬链接 | G 盘实测在两条真实硬链接中仅搜到一条。单文件硬链接枚举验收通过。 |
| UNC、MTP、云盘 | 实测机只有 IPC 共享，未发现可用文件型 SMB 端点、在线 WPD 设备和已配置 OneDrive。真实 UNC、MTP、云盘待有环境后复验。虚拟设备写入尚未实现。 |
| 预览 | 基础 Shell 属性、图标探针通过。发现 12 项 Windows／Microsoft 预览处理器注册，未发现第三方预览处理器供实测。 |

```powershell
cargo test --offline --release --locked --manifest-path file-engine/Cargo.toml --all-targets
cargo clippy --offline --locked --manifest-path file-engine/Cargo.toml --all-targets -- -D warnings
cargo run --offline --release --locked --manifest-path file-engine/Cargo.toml --example file_engine_probe -- F:/path/new-operations-fixture G:/path/new-move-fixture
cargo run --offline --release --locked --manifest-path file-engine/Cargo.toml --example mft_probe -- G F:/path/new-index.sqlite G:/path/new-index-fixture
```

各探针参数须使用测试专属的新路径，且其父目录已经存在。跨卷探针的两个夹具目录必须分属两个卷。
