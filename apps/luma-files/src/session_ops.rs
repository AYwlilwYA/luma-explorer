use super::*;

#[derive(Clone)]
pub(super) enum Redo {
    Move(FileAction),
    Local(Change),
}
#[derive(Clone)]
pub(super) struct Change {
    path: PathBuf,
    recycled: Option<PathBuf>,
    identity: DeleteIdentity,
    children: Vec<(PathBuf, DeleteIdentity)>,
    protect_tree: bool,
}
fn tree(root: &Path) -> Result<Vec<(PathBuf, DeleteIdentity)>, String> {
    let mut pending = vec![root.to_owned()];
    let mut out = vec![];
    while let Some(dir) = pending.pop() {
        for child in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            if out.len() >= 10000 {
                return Err("目录过大，无法安全撤销".into());
            }
            let path = child.map_err(|e| e.to_string())?.path();
            if is_reparse(&path.symlink_metadata().map_err(|e| e.to_string())?) {
                return Err("含链接，不能安全撤销".into());
            }
            let stamp = capture_delete_identity(&path).map_err(|e| e.0)?;
            if stamp.is_dir {
                pending.push(path.clone());
            }
            out.push((path, stamp));
        }
    }
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}
impl Change {
    pub(super) fn created(path: &Path) -> Option<Self> {
        let identity = capture_delete_identity(path).ok()?;
        let children = if identity.is_dir {
            tree(path).ok()?
        } else {
            vec![]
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
            children: vec![],
            protect_tree: false,
        }))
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

impl UndoStack {
    pub(super) fn put_local(&mut self, change: Option<Change>, label: String) {
        if let Some(change) = change {
            self.serial -= 1;
            self.local.insert(self.serial, change);
            self.entries.push((self.serial, label));
            self.blocked = false;
        } else {
            self.blocked = true;
        }
    }
    pub(super) fn local_action(&mut self, browser: &Browser, redo: bool) -> Option<String> {
        let (change, label) = if redo {
            let (Redo::Local(c), label) = self.redo.last()? else {
                return None;
            };
            (c, label.clone())
        } else {
            let (id, label) = self.latest()?;
            (self.local.get(id)?, label.clone())
        };
        let verb = if redo { "重做" } else { "撤销" };
        let next = match change.reverse(browser) {
            Ok(v) => v,
            Err(e) => return Some(format!("{verb}失败 · {e}")),
        };
        let missing = next.is_none();
        if redo {
            self.redo.pop();
            self.put_local(next, label.clone());
        } else {
            let (key, _) = self.entries.pop()?;
            self.local.remove(&key);
            if let Some(c) = next {
                self.redo.push((Redo::Local(c), label.clone()));
            } else {
                self.redo.clear();
            }
        }
        Some(format!(
            "已{verb} · {label}{}",
            if missing {
                "，无法继续反向操作"
            } else {
                ""
            }
        ))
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
    stack.put_local(c, label);
    stack.publish(events, hwnd);
}

#[cfg(test)]
#[test]
fn session_recycle_roundtrip(){
    let Some(root)=std::env::var_os("LUMA_OPS_LAB") else{return};
    let dir=PathBuf::from(root).join(format!("ops-{}",std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path=dir.join("a.txt");
    std::fs::write(&path,b"abc").unwrap();
    let b=Browser::start().unwrap();
    let create=Change::created(&path).unwrap();
    let gone=create.reverse(&b).unwrap().expect("recycle receipt");
    assert!(!path.exists());
    let back=gone.reverse(&b).unwrap().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(),b"abc");
    std::fs::write(&path,b"changed").unwrap();
    assert!(back.reverse(&b).is_err());
    let directory=Change::created(&dir).unwrap();
    std::fs::write(dir.join("keep.txt"),b"keep").unwrap();
    assert!(directory.reverse(&b).is_err());
}
