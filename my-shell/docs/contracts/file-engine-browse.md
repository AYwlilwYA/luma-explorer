# 文件管理底座目录浏览切片

关键词 · `Browser`、位置解析、Windows 已知文件夹、目录快照、分页、UNC、目录订阅、改名事件

沿用 `file-engine/` 权威源码以及产品集成路径 `my-shell/crates/file-engine/`。本轮在底座 crate 内实现浏览接口，r37b 已交付源码包作为回退点。浏览工作线程按当前进程权限打开目录，可以在未建立搜索索引时独立工作。诊断使用本 crate 的 `tracing` 事件，默认省略完整路径与文件名。

实现与验收按位置解析、快照分页、变更订阅顺序推进。位置支持绝对本地路径、UNC 及系统已知文件夹。目录枚举用 Windows 批量元数据读取，排序采用确定性快照和有界续页缓存。Windows 订阅绑定目录身份，有序返回新建、删除与改名，发生丢事件时发出重新枚举信号。最终用隔离夹具验证接线，提交新版本源码包与原契约。

## 给宿主与 UI 的接口

| Rust 接口 | 行为 |
|---|---|
| `Browser::start()`、`get_places()` | 启动独立浏览工作队列。返回驱动器和用户目录、桌面、下载、文档、图片、音乐、视频等已知位置。 |
| `resolve_location(Locator)` | 将绝对盘符路径、UNC 路径或 `KnownFolder` 解析成带目录身份的 `LocationRef`。`path()` 提供定位路径，`parent()` 提供上一级定位输入。 |
| `list_entries(request_id, location, options, cursor, limit)` | 返回 `DirectoryPage`。支持按名称、大小或修改时间排序，可设置目录优先、升降序、隐藏项、系统项。默认名称排序、目录优先、隐藏隐藏项和系统项。 |
| `watch_location(location, since_snapshot)` | 返回直接子项订阅。`Ready` 表示已开始监听，`Upserted`、`Removed`、`Renamed` 携带原生名称，改名含旧名和新名。`ResetRequired` 表示需要以新快照重新枚举。 |

读取接口返回可取消的 `Request<T>`。UI 用 `try_result()` 非阻塞读取，后台调用方可用 `wait(timeout)`。订阅用 `try_next()` 接收，与 `cancel()` 或释放订阅配合。引擎使用有界请求和事件队列。文件系统调用正在等待时，取消读取会在该调用返回后丢弃结果。原生目录监控使用重叠 I/O，可取消等待并释放句柄。

`DirectoryPage` 包含请求号、快照号、条目总数和可选续页游标。续页保留原顺序及原条目，绑定目录身份和排序筛选参数，缓存淘汰或过期时返回 `SnapshotExpired`。切换目录、刷新或收到 `ResetRequired` 时用空游标获取新快照。订阅从历史快照启动会送出 `ResetRequired`，联调时先订阅并等待 `Ready`，然后获取初页。订阅看到的事件可用于更新展示或触发刷新。

条目带原生名称、显示名称、基础属性、大小、修改时间及可用的 `ItemRef`。本机 NTFS 同一入口的浏览与 MFT 搜索引用一致，卷和父目录身份已核对。提供方没有文件 ID 时，条目以可浏览数据返回，`item` 为空。目录原路径替换成另一个目录时，既有引用返回 `StaleReference`。 [Windows 批量目录元数据](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_both_dir_info) · [目录变更语义](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw)

## 构建与验收

从 key-shell 根目录运行以下命令。真实探针要求夹具目录尚不存在，MFT 探针还需要对应卷的读取权限。

```powershell
cargo fmt --manifest-path file-engine/Cargo.toml --check
cargo test --offline --locked --manifest-path file-engine/Cargo.toml --all-targets
cargo clippy --offline --locked --manifest-path file-engine/Cargo.toml --all-targets -- -D warnings
cargo run --offline --locked --release --manifest-path file-engine/Cargo.toml --example browse_probe -- F:/PC/key-shell/file-engine/target/browse-probe-001
cargo run --offline --locked --release --manifest-path file-engine/Cargo.toml --example mft_probe -- G F:/PC/key-shell/file-engine/target/browse-probe-001.sqlite3 G:/key-shell-browse-probe-001
```

v0.2.0 的 10 项测试通过。F 盘 Release 探针通过驱动器与已知文件夹、分页顺序、文件大小与身份、隐藏项筛选、旧快照续页、新快照刷新、目录替换检测、订阅取消及重置。中文文件名真实改名事件耗时 1 ms。G 盘 Release 探针验证浏览与 MFT 搜索的 `ItemRef` 相同，MFT 初建并命中 17,633 ms、真实改名续读 155 ms、重启重新回放 154 ms。

UNC 路径规则有测试覆盖，本机环回共享当前不可用，UNC 实机待验收。回收站、库和设备等虚拟位置以及文件写操作属于后续切片。索引和浏览可以分别启动，目录浏览不需要启动 MFT 或 Windows Search。

## 网页端集成

解包后本 crate 路径为 `my-shell/crates/file-engine`。使用既有 `file-engine` 依赖别名，`shell-host` 可从 `file_engine` 导入 `Browser` 和相应类型。产品 `Cargo.lock` 需重新解析底座版本，随后锁定构建。原版 v1.0.0 契约与两段实现说明随包提供。
