use super::*;

#[derive(Clone)]
pub(super) enum Redo {
    Move(FileAction),
    Local(Vec<Step>),
}
#[derive(Clone)]
pub(super) struct Change {
    path: PathBuf,
    recycled: Option<PathBuf>,
    identity: DeleteIdentity,
    children: Arc<[(PathBuf, DeleteIdentity)]>,
    protect_tree: bool,
}
fn tree(root: &Path) -> Result<Arc<[(PathBuf, DeleteIdentity)]>, String> {
    let mut pending = vec![root.to_owned()];
    let mut out = vec![];
    while let Some(dir) = pending.pop() {
        for child in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            out.try_reserve(1).map_err(|_| "内存不足，不能安全撤销")?;
            let path = child.map_err(|e| e.to_string())?.path();
            if is_reparse(&path.symlink_metadata().map_err(|e| e.to_string())?) {
                return Err("含链接，不能安全撤销".into());
            }
            let stamp = capture_delete_identity(&path).map_err(|e| e.0)?;
            if stamp.is_dir {
                pending.push(path.clone());
            }
            out.push((
                path.strip_prefix(root)
                    .map_err(|_| "子项超出目录")?
                    .to_owned(),
                stamp,
            ));
        }
    }
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(out.into())
}
impl Change {
    pub(super) fn created(path: &Path) -> Option<Self> {
        let identity = capture_delete_identity(path).ok()?;
        let children = if identity.is_dir {
            tree(path).ok()?
        } else {
            Arc::from([])
        };
        Some(Self {
            path: path.to_owned(),
            identity,
            recycled: None,
            children,
            protect_tree: true,
        })
    }
    pub(super) fn recycle(
        browser: &Browser,
        path: &Path,
        expected: Option<&DeleteIdentity>,
    ) -> Result<Option<Self>, String> {
        let identity = capture_delete_identity(path).map_err(|e| e.0)?;
        if expected.is_some_and(|id| id != &identity) {
            return Err("内容已变更，已停止".into());
        }
        let error = |e| friendly_error(&e);
        let source = browser
            .resolve_file_target(path.to_owned())
            .and_then(wait_result)
            .map_err(error)?;
        let batch = browser
            .file_batch(vec![FileAction::Recycle(source)], Collision::Fail)
            .map_err(error)?;
        let receipt = match wait_result(batch.request).map_err(error)?.pop() {
            Some(ItemResult::Done { recycled, .. }) => recycled,
            Some(ItemResult::Failed(e)) => return Err(error(e)),
            _ => return Err("请核对回收站中的结果".into()),
        };
        let r = receipt.and_then(|r| {
            browser
                .shell_entry(ShellLocation::Item(r))
                .and_then(wait_result)
                .ok()?
                .file_system_path
        });
        let Some(r) = r.filter(|p| is_recycle_bin_path(p)) else {
            return Ok(None);
        };
        let Ok(key) = capture_delete_identity(&r) else {
            return Ok(None);
        };
        if !identity.same_object(&key) {
            return Ok(None);
        }
        Ok(Some(Self {
            path: path.to_owned(),
            identity: key,
            recycled: Some(r),
            children: Arc::from([]),
            protect_tree: false,
        }))
    }
    fn preflight(&self) -> Result<(), String> {
        let path = self.recycled.as_ref().unwrap_or(&self.path);
        if capture_delete_identity(path).map_err(|e| e.0)? != self.identity {
            return Err("项目已被替换或修改".into());
        }
        if self.recycled.is_some() && self.path.try_exists().map_err(|e| e.to_string())? {
            return Err("还原位置已存在同名项目".into());
        }
        if self.recycled.is_none()
            && self.protect_tree
            && self.identity.is_dir
            && tree(path)? != self.children
        {
            return Err("文件夹内容已变更，保留当前文件".into());
        }
        Ok(())
    }
    pub(super) fn reverse(&self, browser: &Browser) -> Result<Option<Self>, String> {
        let _guard = RecycleOpGuard::try_acquire().ok_or("回收站正在使用")?;
        if let Some(r) = &self.recycled {
            if capture_delete_identity(r).map_err(|e| e.0)? != self.identity {
                return Err("回收站条目已改变".into());
            }
            restore_checked(r, Some(&self.path)).map_err(str::to_owned)?;
            let Ok(id) = capture_delete_identity(&self.path) else {
                return Ok(None);
            };
            if !self.identity.same_object(&id) {
                return Ok(None);
            }
            return Ok(Some(Self {
                identity: id,
                recycled: None,
                ..self.clone()
            }));
        }
        if self.protect_tree && self.identity.is_dir && tree(&self.path)? != self.children {
            return Err("文件夹内容已变更，保留当前文件".into());
        }
        let mut next = Self::recycle(browser, &self.path, Some(&self.identity))?;
        if let Some(ref mut r) = next {
            r.protect_tree = self.protect_tree;
            r.children = self.children.clone();
        }
        Ok(next)
    }
}

#[derive(Clone)]
pub(super) enum Step {
    Recycle(Change),
    Saved(i64),
    Replay(FileAction),
}

impl Step {
    fn reverse(&self, browser: &Browser) -> Result<Option<Self>, String> {
        match self {
            Self::Recycle(c) => c.reverse(browser).map(|x| x.map(Self::Recycle)),
            Self::Saved(id) => {
                match browser
                    .apply_saved_undo(undo_journal_path(), *id)
                    .and_then(wait_result)
                    .map_err(|e| friendly_error(&e))?
                {
                    ItemResult::Done { undo, .. } => {
                        Ok(undo.map(|u| Self::Replay(u.into_action())))
                    }
                    ItemResult::Failed(e) => Err(friendly_error(&e)),
                    _ => Err("移动未执行".into()),
                }
            }
            Self::Replay(action) => {
                match replay_move(browser, action.clone()).map_err(|e| friendly_error(&e))? {
                    ItemResult::Done {
                        undo, recovery_id, ..
                    } => Ok(persist_undo(browser, undo, recovery_id)
                        .ok()
                        .map(Self::Saved)),
                    _ => Err("移动未执行".into()),
                }
            }
        }
    }
}

fn preflight(browser: &Browser, steps: &[Step]) -> Result<(), String> {
    let mut ids = Vec::new();
    for step in steps {
        match step {
            Step::Recycle(c) => c.preflight()?,
            Step::Saved(id) => ids.push(*id),
            Step::Replay(action) => action.preflight_move().map_err(|e| friendly_error(&e))?,
        }
    }
    if !ids.is_empty() {
        browser
            .preflight_saved_moves(undo_journal_path(), ids)
            .and_then(wait_result)
            .map_err(|e| friendly_error(&e))?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Moves(Vec<(i64, String)>);
impl Moves {
    pub(super) fn record(
        &mut self,
        entry: Option<(i64, String)>,
        ordinary: bool,
        log: &UndoLog,
        events: &Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd: isize,
    ) {
        if ordinary && let Some((id, label)) = &entry {
            self.0.push((*id, label.clone()));
            return;
        }
        self.flush(log, events, hwnd);
        record_undo(log, entry, events, hwnd);
    }
    pub(super) fn flush(
        &mut self,
        log: &UndoLog,
        events: &Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd: isize,
    ) {
        let n = self.0.len();
        if n == 0 {
            return;
        }
        if n == 1 {
            return record_undo(log, self.0.pop(), events, hwnd);
        }
        let mut stack = log.lock().unwrap_or_else(|e| e.into_inner());
        stack.redo.clear();
        stack.put_group(
            self.0.drain(..).map(|(id, _)| Step::Saved(id)).collect(),
            format!("移动 {n} 项"),
        );
        stack.publish(events, hwnd);
        tracing::debug!(target:"luma_files::history",n,"move group recorded");
    }
}

impl UndoStack {
    pub(super) fn record_renames(&mut self, ids: Vec<i64>, missing: usize) {
        let n = ids.len();
        if n == 0 && missing == 0 {
            return;
        }
        self.redo.clear();
        let mut label = format!("重命名 {n} 项");
        if missing > 0 {
            label.push_str(&format!("（另 {missing} 项不可撤销）"));
        }
        self.put_group(ids.into_iter().map(Step::Saved).collect(), label);
        tracing::debug!(target:"luma_files::history",n,missing,"rename group recorded");
    }

    fn put_group(&mut self, changes: Vec<Step>, label: String) {
        if changes.is_empty() {
            self.blocked = true;
            return;
        }
        self.serial -= 1;
        self.local.insert(self.serial, changes);
        self.entries.push((self.serial, label));
        self.blocked = false;
    }
    pub(super) fn local_action(&mut self, browser: &Browser, redo: bool) -> Option<String> {
        let (mut group, label) = if redo {
            let (Redo::Local(c), label) = self.redo.last()? else {
                return None;
            };
            (c.clone(), label.clone())
        } else {
            let (key, label) = self.latest()?;
            (self.local.get(key)?.clone(), label.clone())
        };
        let verb = if redo { "重做" } else { "撤销" };
        let total = group.len();
        // 批次先整体核对，执行时逐项再次校验身份。
        if (total > 1 || !matches!(group.first(), Some(Step::Recycle(_))))
            && let Err(e) = preflight(browser, &group)
        {
            return Some(format!("{verb}失败 · {e}，未改动任何项目"));
        }
        let mut inverse = Vec::with_capacity(total);
        let mut error = None;
        while let Some(change) = group.last() {
            match change.reverse(browser) {
                Ok(next) => {
                    group.pop();
                    inverse.extend(next);
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }
        // 只对执行后仍能通过核验的凭据提示可重试。
        let retryable = error.is_some()
            && group
                .last()
                .is_some_and(|step| preflight(browser, std::slice::from_ref(step)).is_ok());
        let done = total - group.len();
        let missing = done - inverse.len();
        tracing::debug!(target:"luma_files::history",redo,total,done,missing,"session group");
        if done > 0 {
            let describe = |n| {
                if n == total {
                    label.clone()
                } else {
                    format!(
                        "{} · {n} 项",
                        label.split_whitespace().next().unwrap_or("文件操作")
                    )
                }
            };
            if redo {
                self.redo.pop();
                if !group.is_empty() {
                    self.redo.push((Redo::Local(group), describe(total - done)));
                }
                self.put_group(inverse, describe(done - missing));
            } else {
                let (key, _) = self.entries.pop()?;
                self.local.remove(&key);
                if !group.is_empty() {
                    self.put_group(group, describe(total - done));
                }
                if missing > 0 {
                    self.redo.clear();
                }
                if !inverse.is_empty() {
                    self.redo
                        .push((Redo::Local(inverse), describe(done - missing)));
                }
            }
        }
        let mut text = if let Some(e) = error {
            let hint = if retryable {
                "剩余项目可重试"
            } else {
                "请先核对未完成的项目"
            };
            format!("{verb} {done}/{total} 项 · {e}，{hint}")
        } else {
            format!("已{verb} · {label}")
        };
        if missing > 0 {
            text.push_str(&format!("，{missing} 项无法继续反向操作"));
        }
        Some(text)
    }
}

#[derive(Default)]
pub(super) struct Group {
    changes: Vec<Change>,
    missing: usize,
}
impl Group {
    pub(super) fn add(&mut self, change: Option<Change>) {
        if let Some(c) = change {
            self.changes.push(c)
        } else {
            self.missing += 1
        }
    }
    pub(super) fn publish(
        self,
        verb: &str,
        log: &UndoLog,
        events: &Arc<Mutex<Vec<WorkerEvent>>>,
        hwnd: isize,
    ) {
        let n = self.changes.len();
        if n + self.missing == 0 {
            return;
        }
        let mut stack = log.lock().unwrap_or_else(|e| e.into_inner());
        stack.redo.clear();
        let label = if n == 1 {
            format!(
                "{verb} {}",
                self.changes[0]
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            )
        } else {
            format!("{verb} {n} 项")
        };
        stack.put_group(
            self.changes.into_iter().map(Step::Recycle).collect(),
            if self.missing > 0 {
                format!("{label}（另 {} 项不可撤销）", self.missing)
            } else {
                label
            },
        );
        stack.publish(events, hwnd);
        tracing::debug!(target:"luma_files::history",n,missing=self.missing,"group recorded");
        if self.missing > 0 {
            emit(
                events,
                hwnd,
                WorkerEvent::Toast(format!("{verb}完成，{} 项无法安全撤销", self.missing)),
            );
        }
    }
}
pub(super) fn record(
    log: &UndoLog,
    c: Option<Change>,
    label: String,
    events: &Arc<Mutex<Vec<WorkerEvent>>>,
    hwnd: isize,
) {
    let mut stack = log.lock().unwrap_or_else(|e| e.into_inner());
    stack.redo.clear();
    stack.put_group(c.into_iter().map(Step::Recycle).collect(), label);
    stack.publish(events, hwnd);
}

#[cfg(test)]
#[test]
fn session_recycle_roundtrip() {
    let Some(root) = std::env::var_os("LUMA_OPS_LAB") else {
        return;
    };
    let dir = PathBuf::from(root).join(format!("ops-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("a.txt");
    std::fs::write(&path, b"abc").unwrap();
    let b = Browser::start().unwrap();
    let create = Change::created(&path).unwrap();
    let gone = create.reverse(&b).unwrap().expect("recycle receipt");
    assert!(!path.exists());
    let back = gone.reverse(&b).unwrap().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    std::fs::write(&path, b"changed").unwrap();
    assert!(back.reverse(&b).is_err());
    let directory = Change::created(&dir).unwrap();
    std::fs::write(dir.join("keep.txt"), b"keep").unwrap();
    assert!(directory.reverse(&b).is_err());
}

#[cfg(test)]
#[test]
fn batch_roundtrip_and_preflight() {
    let Some(root) = std::env::var_os("LUMA_OPS_LAB") else {
        return;
    };
    let dir = PathBuf::from(root).join(format!("group-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let paths = [dir.join("a.txt"), dir.join("b.txt")];
    let mut stack = UndoStack::default();
    for path in &paths {
        std::fs::write(path, b"abc").unwrap();
    }
    let changes = || {
        paths
            .iter()
            .map(|p| Step::Recycle(Change::created(p).unwrap()))
            .collect()
    };
    stack.put_group(changes(), "pair".into());
    let b = Browser::start().unwrap();
    std::fs::write(&paths[0], b"changed").unwrap();
    assert!(stack.local_action(&b, false).unwrap().contains("未改动"));
    assert!(paths.iter().all(|p| p.exists()));
    assert!(stack.redo.is_empty());
    let mut stack = UndoStack::default();
    stack.put_group(changes(), "pair".into());
    for _ in 0..2 {
        let result = stack.local_action(&b, false).unwrap();
        assert!(paths.iter().all(|p| !p.exists()), "{result}");
        assert_eq!((stack.entries.len(), stack.redo.len()), (0, 1));
        let result = stack.local_action(&b, true).unwrap();
        assert!(paths.iter().all(|p| p.exists()), "{result}");
        assert_eq!((stack.entries.len(), stack.redo.len()), (1, 0));
    }
}
#[cfg(test)]
#[test]
fn large_tree_protects_last_item() {
    let Some(root) = std::env::var_os("LUMA_OPS_LAB") else {
        return;
    };
    let dir = PathBuf::from(root).join(format!("large-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for i in 0..10002 {
        std::fs::write(dir.join(format!("{i:05}")), b"a").unwrap();
    }
    let snapshot = Change::created(&dir).unwrap();
    assert_eq!(snapshot.children.len(), 10002);
    snapshot.preflight().unwrap();
    std::fs::write(dir.join("10001"), b"changed").unwrap();
    assert!(snapshot.preflight().is_err());
}

#[cfg(test)]
#[test]
fn move_pair_retry_and_redo() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some(root) = std::env::var_os("LUMA_OPS_LAB") else {
        return;
    };
    let root = PathBuf::from(root).join(format!("move-pair-{}", std::process::id()));
    let from = root.join("from");
    let to = root.join("to");
    std::fs::create_dir_all(from.join("资料")).unwrap();
    std::fs::create_dir(&to).unwrap();
    std::fs::write(from.join("a.txt"), b"first").unwrap();
    std::fs::write(from.join("资料/b.txt"), b"second").unwrap();
    let b = Browser::start().unwrap();
    let mut stack = UndoStack::default();
    let mut steps = vec![];
    for name in ["a.txt", "资料"] {
        let (_, id, ordinary) = journaled_move(
            &b,
            &from.join(name),
            &to,
            Collision::Fail,
            &TransferFlags::default(),
            &mut 0,
            &std::sync::atomic::AtomicU64::new(0),
        )
        .unwrap()
        .unwrap();
        assert!(ordinary);
        steps.push(Step::Saved(id.unwrap()));
    }
    stack.put_group(steps, "移动 2 项".into());
    std::fs::write(from.join("a.txt"), b"blocker").unwrap();
    assert!(stack.local_action(&b, false).unwrap().contains("未改动"));
    assert_eq!(std::fs::read(from.join("a.txt")).unwrap(), b"blocker");
    assert!(to.join("资料/b.txt").exists());
    std::fs::rename(from.join("a.txt"), root.join("blocker")).unwrap();
    for _ in 0..2 {
        let msg = stack.local_action(&b, false).unwrap();
        assert!(
            from.join("资料/b.txt").exists() && from.join("a.txt").exists(),
            "{msg}"
        );
        std::fs::rename(root.join("blocker"), to.join("资料")).unwrap();
        assert!(stack.local_action(&b, true).unwrap().contains("未改动"));
        assert!(from.join("a.txt").exists());
        std::fs::rename(to.join("资料"), root.join("blocker")).unwrap();
        let msg = stack.local_action(&b, true).unwrap();
        assert!(
            to.join("资料/b.txt").exists() && to.join("a.txt").exists(),
            "{msg}"
        );
    }
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(to.join("a.txt"))
        .unwrap();
    let msg = stack.local_action(&b, false).unwrap();
    assert!(msg.contains("1/2") && msg.contains("可重试"), "{msg}");
    assert!(from.join("资料/b.txt").exists() && to.join("a.txt").exists());
    drop(held);
    let msg = stack.local_action(&b, false).unwrap();
    assert!(from.join("a.txt").exists(), "{msg}");
    assert_eq!(std::fs::read(from.join("a.txt")).unwrap(), b"first");
    assert_eq!(std::fs::read(from.join("资料/b.txt")).unwrap(), b"second");
}

#[test]
fn rename_receipts_exclude_skips_and_preserve_partial_success() {
    let mut stack = UndoStack::default();
    stack.record(Some((11, "上一项".into())));
    stack.redo.push((Redo::Local(vec![Step::Saved(12)]), "重做".into()));
    stack.record_renames(vec![], 0);
    assert_eq!(stack.latest().unwrap().0, 11);
    assert_eq!(stack.redo.len(), 1);
    stack.record_renames(vec![13, 14], 1);
    assert!(stack.redo.is_empty());
    let (key, label) = stack.latest().unwrap();
    assert_eq!(label, "重命名 2 项（另 1 项不可撤销）");
    assert!(matches!(stack.local[key].as_slice(), [Step::Saved(13), Step::Saved(14)]));
    stack.record_renames(vec![], 2);
    assert!(stack.latest().is_none());
}
