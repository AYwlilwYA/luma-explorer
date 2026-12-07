# 文件管理底座 v0.3.0

关键词 · Shell 命名空间、文件操作、回收还原、OLE、预览、ZIP、MFT 搜索、跨卷

本地权威源码为 `file-engine/`，网页端产品集成路径为 `my-shell/crates/file-engine/`。宿主沿用 `file-engine` 依赖别名，包名 `key-shell-file-engine`。在产品 workspace 解析 v0.3.0 后锁定构建。本轮发布包包含原版 `v1.0.0` 接口契约。v0.2.0 的已校验 ZIP 可用于回退。

## 可调用能力

| 能力 | Rust 入口和运行边界 |
|---|---|
| 浏览与导航 | 沿用 `Browser` 的普通目录和 UNC 接口。`shell_entry`、`shell_snapshot`、`shell_children` 通过 Windows Shell 映射此电脑、网络、回收站、库、OneDrive。Shell 条目携带可再次解析的 `ShellRef`，允许继续打开提供方设备的子项。虚拟列表快照按名称分页，`ShellWatch` 在宿主提供的同进程窗口上注册刷新消息。 |
| 文件操作 | `file_batch` 在独立写队列执行，返回逐项结果及已处理项与复制字节进度。支持新建文件与目录、改名、复制文件与普通目录、移动、回收、还原和显式永久删除。冲突支持返回冲突、跳过、保留两份。可取消等待中的任务及文件复制；已执行的结果保留。可核实的同卷改名、移动与回收返回会话内撤销令牌。 |
| 系统互操作 | `invoke_native`、`open_with` 和 `with_native_context` 供宿主发起打开、打开方式、属性和系统原生命令。快捷方式支持创建和读取。`security_descriptor` 读取所有者、组和 DACL。`copy_to_clipboard`、`clipboard_items`、`with_transfer_data`、`start_drag`、`transfer_items` 提供 OLE 文件数据，拖放由宿主提交同线程 `IDropSource` 并接收结果。`zip_create`、`zip_extract` 提供 ZIP 归档。 |
| 搜索 | `SearchFilter` 支持目录限制、相对路径文本、扩展名、条目类型、大小和修改时间。先用索引名称和路径，属性条件按需读取。`search_volumes` 将同一查询投递到多个已打开索引，返回逐卷结果和游标，由 UI 汇总。`hard_link_names` 枚举给定本地 NTFS 文件可见的硬链接名称。`search_committed_index` 在已有数据库的 ACL 允许时读取已提交快照。底层仍为 MFT + USN，每卷自有 SQLite 索引由专用写线程维护，查询与写入分离。 |
| 详情和预览 | `shell_properties` 批量读取 Shell 属性，`shell_image` 返回图标或缩略图 BGRA，可指定只读缓存。`cloud_state` 读取 Cloud Files 占位标记。`PreviewSession` 可在宿主窗口内加载支持流初始化且可以进程外激活的注册预览处理器，释放时卸载。 |

文件目标由目录引用和条目引用构成，写入前再次校验身份。跨卷移动当前对文件启用，普通目录移动由同卷 Win32 操作承担。目录复制中途失败时保留实际产物并返回 `OutcomeUnknown`，避免盲目重试或自动移除。ZIP 解压要求新目标目录，对条目名称、符号链接和累计展开大小检查，按文件独占创建。回收使用 `FOFX_RECYCLEONDELETE` 及预处理回调，收到 Windows 回收凭证后，以回收站真实条目发出还原令牌。

动态原生命令和预览需要调用方提供消息循环与窗口。此版本的虚拟对象用于 Shell 导航、详情及 OLE 互操作；本地批量操作入口接收已经校验身份的文件系统对象，回收还原接收回收站对象。

## 剩余覆盖

- 现版卷级数据库仍以 MFT 枚举名称建立索引。硬链接的完整别名发现已提供单文件 API，别名尚未全部进入卷索引。跨卷为逐卷异步分发和分页，合并排序由调用方负责。
- 已授权的已有索引可以只读查询，查询结果经当前令牌检查。直接 MFT 采集仍依赖有权限的进程，安全代理与低权限账户的部署验收尚未完成。
- 文件操作支持逐项冲突结果，交互式冲突续跑、原位覆盖和持久化幂等台账待补足。跨卷目录移动、虚拟设备的协议级批量写入及通用撤销历史也尚待实现。
- UNC、真实 MTP、云占位、特定注册预览处理器、剪贴板和跨应用拖放的实机表现需按宿主及设备复测。普通 Shell 位置、基础属性、图标、回收站与 OLE 数据对象已由独立探针覆盖。
- 本版归档格式为 ZIP。权限支持描述符读取和 Windows 原生属性入口，未提供程序化 ACL 修改。

## 构建与验收

```powershell
cargo fmt --manifest-path file-engine/Cargo.toml --check
cargo test --offline --release --locked --manifest-path file-engine/Cargo.toml --all-targets
cargo clippy --offline --locked --manifest-path file-engine/Cargo.toml --all-targets -- -D warnings
cargo run --offline --release --locked --manifest-path file-engine/Cargo.toml --example file_engine_probe -- F:/PC/key-shell/file-engine/target/v03-operation-fixture
```

`file_engine_probe` 使用新夹具目录，验证批次冲突、复制、改名撤销、硬链接名称、ZIP 往返和路径穿越拒绝、快捷方式、权限属性、Shell 根与图标、无全局剪贴板副作用的 OLE 往返、真实回收和还原。`browse_probe` 与 `mft_probe` 验证 v0.2.0 行为继续工作。诊断复用 `tracing`，默认记录操作名称、耗时和状态，省略被管理文件的路径。

Release 单测 11 项全部通过，Clippy 严格检查通过。F 盘验证了操作与浏览探针，Shell 此电脑枚举 8 项，库枚举 5 项，真实回收有凭证并可还原。G 盘验证 MFT 初建 16,430 ms，真实改名 154 ms，按相对路径和文件大小只读查询已提交索引通过，重启续读 154 ms。两种入口的 `ItemRef` 保持一致。原生拖放、剪贴板写入和第三方预览未在这组无界面验收中实际调起。
