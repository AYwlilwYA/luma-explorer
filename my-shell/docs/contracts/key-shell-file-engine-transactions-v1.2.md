# 文件管理底座契约 v1.2.0 · 归档发布与跨卷目录移动

关键词 · A14、A15、ZIP、同卷暂存、原子发布、跨卷目录移动、持久撤销、保留副本

本契约补充 [文件管理底座 v1.0.0](key-shell-file-engine-v1.md) 和 [打开文件 v1.1.0](key-shell-file-engine-open-v1.1.md)。对应 r73 全工作区审查 A14、A15，随 `key-shell-file-engine` v0.7.0 交付。

## A14 · ZIP

`Browser::zip_create` 和 `Browser::zip_extract` 沿用原有签名与条目计数。引擎在最终目标的父目录新建专用暂存条目，所有生成内容先写入该条目。压缩器收尾或解压校验完成、写入同步并关闭文件后，引擎对整项执行同卷重命名。目标已存在时返回 `Error::Conflict`。

发布前取消返回 `Error::Cancelled`。进入重命名后，以重命名结果决定回包。写入、校验或发布失败且清理成功时返回原始错误。清理失败时，`Error::ArchiveStaging { staging, cause }` 携带待检查的暂存路径和原始错误。进程被强制终止可能留下带 `.partial` 后缀的暂存条目。宿主可通过 `tracing` 接收操作结束及清理失败事件。

## A15 · 跨卷目录移动

2026-12-05 用户确认撤销时恢复原位置，并暂存目标副本。目标目录里的修改随副本保留。备份清理由宿主确认后单独发起。

宿主使用 `Browser::file_batch_with_journal(actions, collision, journal)` 处理移动，`journal` 是宿主持有的受保护 SQLite 撤销库，位置须在被移动目录之外。引擎在移动源原件之前持久化跨卷目录记录。完成时 `ItemResult::Done` 的 `recovery_id` 对应 `undo_history` 里的 ID，直接用 `apply_saved_undo` 撤销。同卷撤销继续按原有令牌调用 `save_undo`，旧库打开时会追加恢复记录表。旧 `file_batch` 的跨卷目录结果依旧返回待宿主管理的保留路径。

撤销先验证原位置空闲、源卷备份与目标卷副本的目录身份，然后把当前目标副本移入目标卷的恢复目录，最后把源卷原件移回原位置。原位置冲突可排除后重试。保留路径和记录状态可通过 `cross_volume_recovery_history` 查询。无明确结果的过渡记录显示 `NeedsInspection`，宿主应保留记录并展示路径，由用户核对现场。

`cross_volume_backup_space` 查询当前保留副本的普通文件数和逻辑字节数，跳过重解析条目。统计按文件名计数，用于显示内容规模。宿主展示路径、状态和统计并获得确认后，调用 `discard_cross_volume_backup(journal, id, confirmed_state)`，同时传入确认时的状态。可清理的状态是 `Available`（源卷原件备份）或 `Restored`（暂存的目标副本）。清理会永久移除选中的保留副本。清理 `Available` 前还会验证已发布的目标目录仍是原记录中的目录。清理成功后同 ID 不能再次撤销。

跨卷目录复制沿用 v0.6.0 的元数据覆盖范围。宿主应在恢复记录结束前保护引擎创建的暂存目录。异常终止后的 `NeedsInspection` 记录会保留原路径、目标路径和两卷的备份路径，供宿主呈现并人工核对。底座的原子发布边界是同卷命名空间重命名，整次跨卷操作仍涉及两卷与 SQLite。

## 接入和复现

将包内 `my-shell/crates/file-engine` 合入宿主工作区，按 v0.7.0 更新宿主工作区的依赖锁定。在文件移动的入口传入宿主撤销库，把跨卷结果的 `recovery_id` 纳入普通撤销历史，同时用恢复历史和空间查询驱动备份管理。归档入口沿用原方法，宿主应显示冲突和待检查暂存路径。

在 crate 根目录执行以下命令。跨卷用例要求 Windows 临时目录与指定夹具父目录分属两个可写卷。

```powershell
cargo test --offline --release --locked --lib
$env:KEY_SHELL_TEST_SECOND_VOLUME = 'G:\Temp'
cargo test --offline --release --locked --lib journaled_move_undo_and_discard_across_volumes -- --ignored
cargo clippy --offline --locked --all-targets -- -D warnings
```

回退基线为 `key-shell-file-engine-v0.6.0.zip`。回退时保留数据库和两卷恢复目录，v0.7.0 创建的跨卷记录继续由 v0.7.0 读取和处理。重建 v0.7.0 交付包时，使用 v0.6.0 包内的 PDFium、许可证和历史契约，将独立 `file-engine` 的清单、锁文件、源码和示例放入 `my-shell/crates/file-engine`，把本契约放入 `my-shell/docs/contracts`。
