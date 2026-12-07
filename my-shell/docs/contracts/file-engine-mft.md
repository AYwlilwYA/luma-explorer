# 文件管理底座首个实现

关键词 · Rust、NTFS、MFT、USN、SQLite、索引搜索、交付

本地权威源码落在 `file-engine/`。它可独立 `cargo test` 和构建。交付给网页端后使用产品目录 `my-shell/crates/file-engine`，由产品 workspace 接线。上一轮交付包作为现有依赖和版本的参考。

首个切片从明确选择的本机 NTFS 卷读取 MFT 和 USN，持续更新本地索引数据库，提供可取消的名称查询、索引状态与快照翻页。Windows I/O、索引写入和查询均有独立于调用线程的执行边界，启动时显式指定索引库路径。采用项目现用的 `windows` 和 `tracing` 依赖，索引使用 SQLite WAL。应用可订阅 `file_engine` 的 tracing 事件，默认只记状态、耗时、处理计数和原生错误码。

执行顺序为测试 NTFS 记录边界及事务快照，接入真实卷、查询和索引线程，验证回放、并发读取及 Windows 单卷测试，再向网页端回传源码位置与可用接口。新目录和可复构建的锁文件提供本轮回退边界。

## 调用

`Engine::start('F', absolute_database_path)` 启动一个卷的底座。数据库路径由调用方提供，应位于受访问控制的本地应用数据目录，父目录须存在。索引库、WAL、共享内存和写者锁都位于该目录。采集进程使用调用用户当前令牌读取卷。无卷读取权限或 USN 日志尚未启用时，`index_status()` 返回明确状态。`start` 返回后可按进度读取状态。

用 `Query::by_name(request_id, text, Match::Contains, limit)` 建立查询，调用 `engine.search(query)` 后用 `try_result()` 非阻塞地获取结果，或在后台等待 `SearchTask::wait`。搜索线程返回 `SearchOutput`，包含 `request_id`、覆盖状态和可用页。新输入到来时可调用 `cancel()` 或放弃旧任务。读取下一页时复用原查询参数与 `next_cursor`。索引版本或调用会话变化时，失效游标返回 `SnapshotExpired`。UI 以新快照重新查询。`shutdown()` 等待线程退出，适合后台关闭和探针。

目前实现选定 NTFS 卷的精确、前缀和包含名称搜索，返回原生 UTF-16 名称重建出的相对路径与文件类型。长包含查询走 SQLite FTS5 trigram，中文单字和双字可以在名称索引上匹配。结果发给调用方前用当前令牌验证父目录可列出，并核对 NTFS 文件引用号。默认大小写折叠采用 Rust Unicode 小写规则，Windows 精确排序的一致性还待专门验收。 [SQLite trigram](https://www.sqlite.org/fts5.html#the_trigram_tokenizer)

底座 v0.1.0 主要实现搜索链路。目录浏览与文件操作、跨卷合并、路径字段查询、硬链接别名全覆盖及普通权限进程经代理读取 MFT 均需后续接入。现阶段每个文件引用号索引一个枚举名称，省略无权限或无法解析的结果。UI 可按 `coverage` 区分无快照和零命中。卷索引名称仅供本底座内部使用，应避免对外直接暴露数据库。

## 构建与验证

在 key-shell 根目录执行以下命令。

```powershell
cargo fmt --manifest-path file-engine/Cargo.toml --check
cargo test --offline --locked --manifest-path file-engine/Cargo.toml --all-targets
cargo clippy --offline --locked --manifest-path file-engine/Cargo.toml --all-targets -- -D warnings
```

首次构建在本机依赖缓存为空时去掉 `--offline`。真实卷验证使用已经具备卷读取权限的进程。下面的探针只索引指定卷，并在新建夹具目录内改名。测试目录选在已授权的项目 `target/` 内，填写一组尚不存在的名称。运行后可按项目回收站规则清理。

```powershell
cargo run --offline --release --locked --manifest-path file-engine/Cargo.toml --example mft_probe -- F F:/PC/key-shell/file-engine/target/probe-001.sqlite3 F:/PC/key-shell/file-engine/target/probe-001-fixture
```

探针依次验证 MFT 首次建库、真实 USN 改名、关闭进程内工作线程后的日志续读。索引初建仓促中断时，SQLite WAL 事务保留旧版本。数据库没有提交前，读线程反馈索引尚未就绪；显示上次已提交代时也会携带更新状态。

本机 Release 验收在 G 盘完成。实时数据库有 243,447 个目录项。冷建库并命中夹具用时 20,307 ms，USN 改名命中用时 163 ms，关闭后重新启动并回放改名用时 307 ms，索引版本依次为 1、2、3。F 盘前一实现扫描超过 609 万条，采集后在构建搜索索引阶段触及探针的 360 秒上限。当前版在冷建库末尾集中构建排序索引和 trigram 索引，大卷冷建库与并发压力下的搜索 P95 仍需正式验收。

## 网页端集成

产品 workspace 接入 `crates/file-engine` 作为成员后，可用 `{ path = "crates/file-engine" }` 声明 `key-shell-file-engine` 依赖。产品 workspace 统一维护自身锁文件。独立包保留本地锁文件，方便离开产品 workspace 独立验证。主 UI 交付继续附带 `my-shell/docs/contracts/key-shell-file-engine-v1.md`。
