use super::*;
use crate::state::ConflictKind;
use luma_ui::DialogHit;
use std::fs::{File, OpenOptions};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::sync::atomic::{
    AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};

pub(super) fn ask(
    events: &Arc<Mutex<Vec<WorkerEvent>>>,
    hwnd: isize,
    job_id: u64,
    path: &Path,
    kind: ConflictKind,
    cancel: &Flag,
    pending: &Flag,
) -> DialogHit {
    let (send, reply) = mpsc::channel();
    pending.store(true, Release);
    emit(
        events,
        hwnd,
        WorkerEvent::Conflict(crate::state::ConflictPromptUi {
            job_id,
            file_name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            folder: path.parent().unwrap_or(path).display().to_string(),
            kind,
            send,
        }),
    );
    let choice = loop {
        if cancel.load(Acquire) {
            break DialogHit::Cancel;
        }
        match reply.recv_timeout(Duration::from_millis(150)) {
            Ok(hit) => break hit,
            Err(mpsc::RecvTimeoutError::Disconnected) => break DialogHit::Cancel,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        }
    };
    pending.store(false, Release);
    emit(events, hwnd, WorkerEvent::DropConflict(job_id));
    tracing::debug!(target: "luma_files::conflict", ?kind, ?choice, job_id);
    choice
}

// 目录遍历期间拒绝重命名与重解析点，防止合并流入链接目标。
fn directory(path: &Path, write_attrs: bool) -> Result<File, String> {
    let access = if write_attrs {
        FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES
    } else {
        FILE_READ_ATTRIBUTES
    };
    let file = OpenOptions::new()
        .access_mode(access.0)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
        .map_err(|e| format!("无法锁定目录 {}：{e}", path.display()))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_dir() || is_reparse(&meta) {
        return Err("目录已变化或存在重解析点，已停止合并".into());
    }
    Ok(file)
}

fn disjoint(a: &Path, b: &Path) -> Result<bool, String> {
    let canonical = |p: &Path| {
        std::fs::canonicalize(p)
            .map_err(|e| e.to_string())
            .map(|p| PathBuf::from(p.to_string_lossy().to_lowercase()))
    };
    let a = canonical(a)?;
    let b = canonical(b)?;
    Ok(!a.starts_with(&b) && !b.starts_with(&a))
}

fn directory_attrs(src: &File, dst: &File) -> Result<(), String> {
    let mut info = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(src.as_raw_handle()),
            FileBasicInfo,
            (&raw mut info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
        .map_err(|e| format!("无法读取目录属性：{e}"))?;
        info.ChangeTime = 0;
        info.FileAttributes &= (FILE_ATTRIBUTE_READONLY
            | FILE_ATTRIBUTE_HIDDEN
            | FILE_ATTRIBUTE_ARCHIVE
            | FILE_ATTRIBUTE_SYSTEM
            | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED)
            .0;
        if info.FileAttributes == 0 {
            info.FileAttributes = FILE_ATTRIBUTE_NORMAL.0;
        }
        SetFileInformationByHandle(
            HANDLE(dst.as_raw_handle()),
            FileBasicInfo,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
        .map_err(|e| format!("文件已复制，但目录属性未保存：{e}"))
    }
}

pub(super) struct CopyTree<'a> {
    pub(super) base: &'a mut u64,
    pub(super) bytes: &'a Arc<AtomicU64>,
    pub(super) flags: &'a TransferFlags,
    pub(super) skipped: &'a AtomicU64,
    pub(super) saved: &'a Mutex<Vec<PathBuf>>,
    pub(super) prompt: &'a mut dyn FnMut(&Path, ConflictKind) -> DialogHit,
    pub(super) stopped: &'a Flag,
    pub(super) journal: &'a Path,
}

impl CopyTree<'_> {
    pub(super) fn copy(
        &mut self,
        src: &Path,
        dst: &Path,
        collision: Collision,
        depth: usize,
    ) -> Result<bool, String> {
        if depth > 128 {
            return Err("目录层级过深，已停止复制".into());
        }
        let TransferFlags { cancel, pause } = self.flags;
        wait_transfer(cancel, pause)?;
        let meta = std::fs::symlink_metadata(src).map_err(|e| e.to_string())?;
        if is_reparse(&meta) {
            return Err(format!("不跟随重解析点 {}", src.display()));
        }
        let parent = dst.parent().ok_or("缺少目标文件夹")?;
        let name = dst.file_name().ok_or("目标名称无效")?;
        let source_dir = meta.is_dir().then(|| directory(src, false)).transpose()?;
        if source_dir.is_some() && depth == 0 {
            let original = std::fs::canonicalize(src).map_err(|e| e.to_string())?;
            let target = std::fs::canonicalize(parent).map_err(|e| e.to_string())?;
            if PathBuf::from(target.to_string_lossy().to_lowercase())
                .starts_with(PathBuf::from(original.to_string_lossy().to_lowercase()))
            {
                return Err("不能复制到自身或子文件夹".into());
            }
        }
        let existing = match std::fs::symlink_metadata(dst) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let mut merge = None;
        let mut dest = dst.to_owned();
        let mut replacement = None;
        if let Some(existing) = existing {
            let skip = || {
                self.skipped.fetch_add(1, Relaxed);
                Ok(false)
            };
            if matches!(collision, Collision::Skip) {
                return skip();
            }
            if matches!(collision, Collision::Fail) {
                return Err("目标已存在，未覆盖".into());
            }
            let eligible = meta.is_dir()
                && existing.is_dir()
                && !is_reparse(&existing)
                && local_disk(dst)
                && local_disk(src);
            let guard = if eligible {
                directory(dst, false).ok()
            } else {
                None
            };
            let can_merge = guard.is_some() && disjoint(src, dst)?;
            let stamp = if !meta.is_dir() && existing.is_file() && !is_reparse(&existing) {
                can_replace_copy(src, dst, false)
            } else {
                None
            };
            let kind = if can_merge {
                ConflictKind::Merge
            } else {
                ConflictKind::Copy {
                    can_replace: stamp.is_some(),
                }
            };
            match (self.prompt)(dst, kind) {
                DialogHit::Confirm => {
                    dest = resolve_dest_collision(parent, name, Collision::KeepBoth)?
                        .ok_or("找不到可用名称")?;
                }
                DialogHit::Skip => return skip(),
                DialogHit::Replace if can_merge => merge = guard,
                DialogHit::Replace if stamp.is_some() => {
                    replacement = Some((stamp.unwrap(), backup_path(dst)?));
                }
                _ => {
                    self.stopped.store(true, Release);
                    return Err("已取消本次复制，已完成的项目保留".into());
                }
            }
            wait_transfer(cancel, pause)?;
        }
        if let Some(source) = source_dir {
            let is_new = merge.is_none();
            let target = if let Some(guard) = merge {
                guard
            } else {
                std::fs::create_dir(&dest)
                    .map_err(|e| format!("无法创建目录 {}：{e}", dest.display()))?;
                directory(&dest, true)?
            };
            for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                self.copy(
                    &entry.path(),
                    &dest.join(entry.file_name()),
                    if is_new {
                        Collision::Fail
                    } else {
                        Collision::KeepBoth
                    },
                    depth + 1,
                )?;
            }
            if is_new {
                directory_attrs(&source, &target)?;
            }
        } else if meta.is_file() {
            copy_single_file_cancellable(
                replacement
                    .as_ref()
                    .map(|(stamp, backup)| (*stamp, backup.as_path(), self.journal)),
                src,
                &dest,
                collision,
                self.base,
                self.bytes,
                cancel,
                pause,
            )?;
            if let Some((_, backup)) = replacement {
                self.saved
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(backup);
            }
        } else {
            return Err("不支持的源项目类型".into());
        }
        Ok(true)
    }
}

pub(super) fn local_disk(path: &Path) -> bool {
    let Some(std::path::Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let std::path::Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    let root = windows::core::HSTRING::from(format!("{}:\\", char::from(letter)));
    // 仅允许可移动磁盘和本地固定磁盘参与合并或替换。
    path.is_absolute() && matches!(unsafe { GetDriveTypeW(&root) }, 2 | 3)
}

fn backup_path(dst: &Path) -> Result<PathBuf, String> {
    let seq = PART_FILE_SEQ.fetch_add(1, Relaxed);
    let mut name = dst.file_stem().ok_or("目标名称无效")?.to_os_string();
    name.push(format!(" (旧版 {}-{seq})", std::process::id()));
    if let Some(ext) = dst.extension() {
        name.push(".");
        name.push(ext);
    }
    Ok(dst.with_file_name(name))
}

pub(super) fn move_candidates(src: &Path, dst: &Path) -> Option<(TargetStamp, TargetStamp)> {
    if !local_disk(src) || !local_disk(dst) || src.file_name()? != dst.file_name()? {
        return None;
    }
    let (_, incoming) = locked_target(src)?;
    let (_, outgoing) = locked_target(dst)?;
    (incoming.volume == outgoing.volume && incoming.id != outgoing.id
        && incoming.id != (0,0) && outgoing.id != (0,0)).then_some((incoming, outgoing))
}

pub(super) fn replace_move(
    browser: &Browser, src: &Path, dst: &Path, expected: (TargetStamp, TargetStamp),
    journal: &Path, flags: &TransferFlags,
) -> Result<(PathBuf, Option<UndoAction>), String> {
    let name = dst.file_name().ok_or("目标名称无效")?;
    let parent = dst.parent().ok_or("缺少目标目录")?;
    let _guard = directory(parent, false)?;
    let source = browser.resolve_file_target(src.to_owned()).and_then(wait_result)
        .map_err(|e| friendly_error(&e))?;
    let folder = browser.resolve_location(Locator::Path(parent.to_owned())).and_then(wait_result)
        .map_err(|e| friendly_error(&e))?;
    let (incoming, stamp) = locked_target(src).ok_or("源文件不可用，已停止移动")?;
    if stamp != expected.0 || stamp.volume != expected.1.volume || stamp.id == expected.1.id {
        return Err("源文件在确认期间已变化，已停止移动".into());
    }
    let backup = backup_path(dst)?;
    wait_transfer(&flags.cancel, &flags.pause)?;
    publish_replacement(dst, expected.1, &backup, Some((journal, &incoming, ReplacementMode::Move)), ||
        rename_locked(&incoming, dst))?;
    drop(incoming);
    let undo = UndoAction::after_verified_rename(&source, &folder, name);
    tracing::info!(target:"luma_files::replacement", undo = undo.is_some(), "同卷移动替换已提交");
    Ok((backup, undo))
}

// 只修改未发布的副本，不修改移动源文件。
pub(super) fn preserve_target_security(original: &File, stage: &File) -> Result<(), String> {
    use windows::Win32::Security::*;
    fn descriptor(file: &File, mask: OBJECT_SECURITY_INFORMATION) -> Result<Vec<u32>, String> {
        let handle = HANDLE(file.as_raw_handle());
        let mut len = 0;
        let _ = unsafe {
            GetKernelObjectSecurity(handle, mask.0, None, 0, &mut len)
        };
        if !(20..=1_048_576).contains(&len) {
            return Err("无法核对文件权限，已停止替换".into());
        }
        let mut buffer = vec![0u32; (len as usize).div_ceil(4)];
        let sd = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
        unsafe {
            GetKernelObjectSecurity(handle, mask.0, Some(sd), len, &mut len)
        }
        .map_err(|e| format!("无法读取访问控制表：{e}"))?;
        Ok(buffer)
    }
    for mask in [OWNER_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, DACL_SECURITY_INFORMATION] {
        let mut old = descriptor(original, mask)?;
        if descriptor(stage, mask)? == old {
            continue;
        }
        let sd = PSECURITY_DESCRIPTOR(old.as_mut_ptr().cast());
        let mut flags = mask;
        if mask == DACL_SECURITY_INFORMATION {
            let mut control = 0;
            let mut rev = 0;
            unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut rev) }
                .map_err(|e| e.to_string())?;
            flags |= if control & SE_DACL_PROTECTED.0 != 0 {
                PROTECTED_DACL_SECURITY_INFORMATION
            } else {
                UNPROTECTED_DACL_SECURITY_INFORMATION
            };
            use windows::Win32::Security::Authorization::{SetSecurityInfo, SE_FILE_OBJECT};
            let mut present = windows::core::BOOL::default();
            let mut defaulted = windows::core::BOOL::default();
            let mut dacl = std::ptr::null_mut();
            unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) }
                .map_err(|e| e.to_string())?;
            if !present.as_bool() || dacl.is_null() {
                return Err("无法安全复现空访问控制表，已停止替换".into());
            }
            unsafe { SetSecurityInfo(HANDLE(stage.as_raw_handle()), SE_FILE_OBJECT, flags,
                None, None, Some(dacl), None) }.ok()
                .map_err(|e| format!("无法保留访问权限及继承状态：{e}"))?;
            continue;
        }
        unsafe { SetKernelObjectSecurity(HANDLE(stage.as_raw_handle()), flags, sd) }
            .map_err(|e| format!("无法保留目标所有者、组或访问权限，已停止替换：{e}"))?;
    }
    let mask = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    if descriptor(stage, mask)? != descriptor(original, mask)? {
        return Err("替换文件权限与原目标不一致，已停止提交".into());
    }
    stage.sync_all().map_err(|e| e.to_string())
}

#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Receipt {
    destination: PathBuf,
    backup: PathBuf,
    original: TargetStamp,
    replacement: TargetStamp,
}

pub(super) fn prepare(
    root: &Path,
    destination: &Path,
    backup: &Path,
    original: TargetStamp,
    stage: &File,
) -> Result<File, String> {
    use std::io::Write;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(stage.as_raw_handle()), &mut info) }
        .map_err(|e| e.to_string())?;
    let rec = Receipt {
        destination: destination.to_owned(),
        backup: backup.to_owned(),
        original,
        replacement: TargetStamp::from_info(info),
    };
    if !rec.valid() {
        return Err("备份路径或标识无效，已停止替换".into());
    }
    let data = serde_json::to_vec(&rec).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root).map_err(|e| format!("无法创建恢复目录：{e}"))?;
    let _guard = directory(root, false)?;
    let seq = PART_FILE_SEQ.fetch_add(1, Relaxed);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let path = root.join(format!("replace-{time}-{}-{seq}.json", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .access_mode((FILE_GENERIC_WRITE | DELETE).0)
        .open(path)
        .map_err(|e| format!("无法登记备份：{e}"))?;
    if let Err(e) = file.write_all(&data).and_then(|_| file.sync_all()) {
        discard_stage(HANDLE(file.as_raw_handle()));
        return Err(format!("无法保存恢复记录：{e}"));
    }
    tracing::debug!(target:"luma_files::replacement", "备份收据已写入");
    Ok(file)
}

impl Receipt {
    fn valid(&self) -> bool {
        let (Some(name), Some(stem)) = (
            self.backup.file_stem().and_then(|s| s.to_str()),
            self.destination.file_stem().and_then(|s| s.to_str()),
        ) else {
            return false;
        };
        let marker = name
            .strip_prefix(stem)
            .and_then(|s| s.strip_prefix(" (旧版 "))
            .and_then(|s| s.strip_suffix(')'));
        marker.is_some_and(|m| {
            m.split_once('-')
                .is_some_and(|(pid, seq)| pid.parse::<u32>().is_ok() && seq.parse::<u64>().is_ok())
        }) && self.destination.extension() == self.backup.extension()
            && self.destination.parent() == self.backup.parent()
            && local_disk(&self.destination)
            && local_disk(&self.backup)
            && !self
                .destination
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            && self.original.id != (0, 0)
            && self.replacement.id != (0, 0)
            && self.original.volume == self.replacement.volume
            && self.original.id != self.replacement.id
    }
    fn read(path: &Path) -> Option<(Self, File)> {
        use std::io::Read;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .access_mode((FILE_GENERIC_READ | DELETE).0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || is_reparse(&meta) || meta.len() > 262144 {
            return None;
        }
        let rec: Self = serde_json::from_reader((&file).take(262144)).ok()?;
        rec.valid().then_some((rec, file))
    }
    fn old(&self) -> Result<File, String> {
        if !self.valid() {
            return Err("记录无效".into());
        }
        locked_target(&self.backup)
            .filter(|(_, stamp)| *stamp == self.original)
            .map(|p| p.0)
            .ok_or_else(|| "旧版已变化、不存在或被占用，未处理".into())
    }
    fn current(&self) -> Option<File> {
        locked_target(&self.destination)
            .filter(|(_, stamp)| *stamp == self.replacement)
            .map(|p| p.0)
    }
    fn restore(&self) -> Result<PathBuf, String> {
        let file = self.old()?;
        let path = resolve_dest_collision(
            self.destination.parent().ok_or("缺少恢复目录")?,
            self.destination.file_name().ok_or("恢复名称无效")?,
            Collision::KeepBoth,
        )?
        .ok_or("名称不可用")?;
        rename_locked(&file, &path).map_err(|e| format!("恢复失败，旧版未修改：{e}"))?;
        Ok(path)
    }
    fn clean_confirmed(&self) -> Result<(), String> {
        let file = self.old()?;
        let _current = self.current().ok_or("新文件已变化，禁止清理旧版")?;
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&raw const disposition).cast(),
                std::mem::size_of_val(&disposition) as u32,
            )
        }
        .map_err(|e| format!("无法清理旧版：{e}"))
    }
}

pub(super) fn review(events: &Arc<Mutex<Vec<WorkerEvent>>>, hwnd: isize) {
    let root = data_dir().join("replacements");
    let notice = |msg: String| emit(events, hwnd, WorkerEvent::Toast(msg));
    let items = match std::fs::read_dir(&root) {
        Ok(items) => items,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            notice("暂无替换备份".into());
            return;
        }
        Err(e) => {
            notice(format!("无法读取替换记录：{e}"));
            return;
        }
    };
    let mut records: Vec<_> = items
        .flatten()
        .filter(|e| {
            e.file_name().to_string_lossy().starts_with("replace-")
                && e.path().extension().is_some_and(|x| x == "json")
        })
        .collect();
    records.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
    let mut shown = 0;
    let mut inspect = 0;
    for entry in records {
        let Some((rec, receipt)) = Receipt::read(&entry.path()) else {
            inspect += 1;
            continue;
        };
        if rec.old().is_err() {
            inspect += 1;
            continue;
        }
        shown += 1;
        let job = TRANSFER_JOB_SEQ.fetch_add(1, Relaxed);
        let prompt = |kind| {
            ask(
                events,
                hwnd,
                job,
                &rec.backup,
                kind,
                &Flag::default(),
                &Flag::default(),
            )
        };
        let can_clean = rec.current().is_some();
        let result = match prompt(ConflictKind::Review { can_clean }) {
            DialogHit::Skip => continue,
            DialogHit::Confirm => rec
                .restore()
                .map(|p| format!("已恢复旧版至 {}", p.display())),
            DialogHit::Replace if can_clean => {
                if prompt(ConflictKind::Cleanup) != DialogHit::Confirm {
                    continue;
                }
                rec.clean_confirmed()
                    .map(|()| "已清理选定的旧版备份".into())
            }
            _ => return,
        };
        tracing::debug!(target:"luma_files::replacement",job,success=result.is_ok(),"备份处理完成");
        match result {
            Ok(msg) => {
                if !discard_stage(HANDLE(receipt.as_raw_handle())) {
                    inspect += 1;
                }
                notice(msg);
                emit(events, hwnd, WorkerEvent::RefreshPane(PaneId::Left));
                emit(events, hwnd, WorkerEvent::RefreshPane(PaneId::Right));
            }
            Err(e) => notice(e),
        }
    }
    if inspect > 0 {
        notice(format!(
            "{inspect} 条替换记录已变化、被占用或需检查，未清理"
        ));
    } else if shown == 0 {
        notice("暂无替换备份".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sandbox() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "luma-merge-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            PART_FILE_SEQ.fetch_add(1, Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        root
    }

    fn run(
        root: &Path,
        prompt: &mut dyn FnMut(&Path, ConflictKind) -> DialogHit,
    ) -> Result<(bool, u64), String> {
        let skipped = AtomicU64::default();
        let mut tree = CopyTree {
            base: &mut 0,
            bytes: &Arc::default(),
            flags: &TransferFlags::default(),
            skipped: &skipped,
            saved: &Mutex::default(),
            prompt,
            stopped: &Flag::default(),
            journal: &root.join("log"),
        };
        let copied = tree.copy(&root.join("in"), &root.join("out"), Collision::KeepBoth, 0)?;
        Ok((copied, skipped.load(Relaxed)))
    }

    #[test]
    fn move_replacement_is_reversible_and_preserves_streams() {
        let root = sandbox();
        let src = root.join("new/item.txt");
        let dst = root.join("old/item.txt");
        fs::create_dir(root.join("new")).unwrap();
        fs::create_dir(root.join("old")).unwrap();
        fs::write(&src, b"incoming").unwrap();
        fs::write(&dst, b"outgoing").unwrap();
        fs::write(src.with_file_name("item.txt:note"), b"annotation").unwrap();
        let stamps = move_candidates(&src, &dst).unwrap();
        let browser = Browser::start().unwrap();
        let (backup, undo) = replace_move(&browser, &src, &dst, stamps, &root.join("log"),
            &TransferFlags::default()).unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(&backup).unwrap(), b"outgoing");
        assert_eq!(fs::read(&dst).unwrap(), b"incoming");
        assert_eq!(fs::read(dst.with_file_name("item.txt:note")).unwrap(), b"annotation");
        let journal = root.join("undo.db");
        let id = wait_result(browser.save_undo(journal.clone(), undo.unwrap()).unwrap()).unwrap();
        let result = wait_result(browser.apply_saved_undo(journal, id).unwrap()).unwrap();
        assert!(matches!(result, ItemResult::Done { .. }));
        assert_eq!(fs::read(&src).unwrap(), b"incoming");
        let path = fs::read_dir(root.join("log")).unwrap().next().unwrap().unwrap().path();
        let (receipt, _guard) = Receipt::read(&path).unwrap();
        assert!(receipt.clean_confirmed().is_err());
        assert_eq!(receipt.restore().unwrap(), dst);
        assert_eq!(fs::read(dst).unwrap(), b"outgoing");
    }

    #[test]
    fn move_replacement_refuses_changed_objects_and_cancel() {
        let root = sandbox();
        let src = root.join("item");
        let dst = root.join("old/item");
        fs::create_dir(root.join("old")).unwrap();
        fs::write(&src, b"one").unwrap();
        fs::write(&dst, b"two").unwrap();
        let browser = Browser::start().unwrap();
        let flags = TransferFlags::default();
        let attempt = |stamps| replace_move(&browser, &src, &dst, stamps, &root.join("log"), &flags);
        let before = move_candidates(&src, &dst).unwrap();
        fs::rename(&src, root.join("original")).unwrap();
        fs::write(&src, b"one").unwrap();
        assert!(attempt(before).is_err());
        let before = move_candidates(&src, &dst).unwrap();
        fs::write(&dst, b"changed").unwrap();
        assert!(attempt(before).is_err());
        flags.cancel.store(true, Release);
        assert!(attempt(move_candidates(&src, &dst).unwrap()).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"one");
        assert_eq!(fs::read(&dst).unwrap(), b"changed");
        assert!(!root.join("log").exists());
        fs::hard_link(&src, root.join("link")).unwrap();
        assert!(move_candidates(&src, &dst).is_none());
    }

    #[test]
    fn copy_replacement_preserves_protected_permissions() {
        use std::os::windows::process::CommandExt;
        use windows::Win32::Security::*;
        let root = sandbox();
        let dst = root.join("out");
        fs::write(root.join("in"), b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let status = std::process::Command::new("icacls.exe").creation_flags(0x08000000)
            .arg(&dst).arg("/inheritance:d").output().unwrap();
        assert!(status.status.success());
        let snapshot = || {
            let f = File::open(&dst).unwrap();
            let mut bytes = vec![0u32; 16384];
            let mut used = 0;
            let mask = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
            unsafe {
                let sd = PSECURITY_DESCRIPTOR(bytes.as_mut_ptr().cast());
                GetKernelObjectSecurity(HANDLE(f.as_raw_handle()), mask.0, Some(sd), 65536, &mut used).unwrap();
                let mut control = 0;
                let mut rev = 0;
                GetSecurityDescriptorControl(sd, &mut control, &mut rev).unwrap();
                assert_ne!(control & SE_DACL_PROTECTED.0, 0);
            }
            bytes.truncate((used as usize).div_ceil(4));
            bytes
        };
        let previous = snapshot();
        run(&root, &mut |_, _| DialogHit::Replace).unwrap();
        assert_eq!(previous, snapshot());
        assert_eq!(fs::read(dst).unwrap(), b"new");
    }

    #[test]
    fn copy_replacement_merges_target_only_streams() {
        let root = sandbox();
        fs::write(root.join("in"), b"new").unwrap();
        fs::write(root.join("out"), b"old").unwrap();
        fs::write(root.join("in:shared"), b"source wins").unwrap();
        fs::write(root.join("out:Shared"), b"superseded").unwrap();
        fs::write(root.join("out:only"), b"preserve").unwrap();
        run(&root, &mut |_, _| DialogHit::Replace).unwrap();
        assert_eq!(fs::read(root.join("out:shared")).unwrap(), b"source wins");
        assert_eq!(fs::read(root.join("out:only")).unwrap(), b"preserve");
        assert_eq!(fs::read(root.join("out")).unwrap(), b"new");
    }

    #[test]
    fn merge_conflicts_resolve_each_child_and_preserve_source() {
        let root = sandbox();
        for folder in ["in/group", "out/group"] {
            let dir = root.join(folder);
            fs::create_dir_all(&dir).unwrap();
            for name in ["skip.txt", "keep.txt", "replace.txt"] {
                fs::write(dir.join(name), folder).unwrap();
            }
        }
        fs::write(root.join("in/group/new.txt"), b"source").unwrap();
        fs::write(root.join("out/other.txt"), b"sentinel").unwrap();
        let mut count = 0;
        let result = run(&root, &mut |path, kind| {
            count += 1;
            match kind {
                ConflictKind::Merge => DialogHit::Replace,
                ConflictKind::Copy { can_replace: true } if path.ends_with("replace.txt") => {
                    DialogHit::Replace
                }
                ConflictKind::Copy { .. } if path.ends_with("keep.txt") => DialogHit::Confirm,
                ConflictKind::Copy { .. } if path.ends_with("skip.txt") => DialogHit::Skip,
                _ => panic!("unexpected choice {path:?} {kind:?}"),
            }
        })
        .unwrap();
        assert_eq!(result, (true, 1));
        assert_eq!(count, 5);
        for (path, expected) in [
            ("out/other.txt", "sentinel"),
            ("out/group/skip.txt", "out/group"),
            ("out/group/keep.txt", "out/group"),
            ("out/group/keep (2).txt", "in/group"),
            ("out/group/replace.txt", "in/group"),
            ("in/group/replace.txt", "in/group"),
            ("out/group/new.txt", "source"),
        ] {
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), expected);
        }
        let log = fs::read_dir(root.join("log"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let (rec, _file) = Receipt::read(&log).unwrap();
        let restored = rec.restore().unwrap();
        assert!(restored.ends_with("replace (2).txt"));
        assert_eq!(fs::read_to_string(&restored).unwrap(), "out/group");
        assert_eq!(fs::read_to_string(&rec.destination).unwrap(), "in/group");
        assert!(rec.restore().is_err());
    }

    #[test]
    fn merge_cancel_or_skip_never_changes_target_and_new_folder_keeps_time() {
        let root = sandbox();
        fs::create_dir(root.join("in")).unwrap();
        fs::create_dir(root.join("out")).unwrap();
        fs::write(root.join("in/a"), b"new").unwrap();
        fs::write(root.join("out/a"), b"old").unwrap();
        assert!(
            run(
                &root,
                &mut |_, kind| if matches!(kind, ConflictKind::Merge) {
                    DialogHit::Replace
                } else {
                    DialogHit::Cancel
                }
            )
            .is_err()
        );
        assert_eq!(run(&root, &mut |_, _| DialogHit::Skip).unwrap(), (false, 1));
        assert_eq!(fs::read(root.join("out/a")).unwrap(), b"old");
        let when = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        directory(&root.join("in"), true)
            .unwrap()
            .set_modified(when)
            .unwrap();
        assert_eq!(
            run(&root, &mut |_, _| DialogHit::Confirm).unwrap(),
            (true, 0)
        );
        assert_eq!(
            fs::metadata(root.join("out (2)"))
                .unwrap()
                .modified()
                .unwrap(),
            when
        );
        assert_eq!(fs::read(root.join("out (2)/a")).unwrap(), b"new");
        assert!(!disjoint(&root, &root.join("in")).unwrap());
    }

    #[test]
    fn receipt_recovers_after_old_name_was_moved_before_commit() {
        let root = sandbox();
        let dest = root.join("result.txt");
        let backup = root.join("result (旧版 10-11).txt");
        fs::write(&dest, b"old").unwrap();
        let (file, stamp) = locked_target(&dest).unwrap();
        let stage = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(root.join("part"))
            .unwrap();
        let guard = prepare(&root.join("log"), &dest, &backup, stamp, &stage).unwrap();
        rename_locked(&file, &backup).unwrap();
        drop((guard, file, stage));
        let log = fs::read_dir(root.join("log"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let (rec, _file) = Receipt::read(&log).unwrap();
        assert!(rec.clean_confirmed().is_err());
        assert_eq!(rec.restore().unwrap(), dest);
        assert_eq!(fs::read(&dest).unwrap(), b"old");
    }

    #[test]
    fn receipt_rejects_races_and_cleanup_requires_intact_new_file() {
        for scenario in 0..3 {
            let root = sandbox();
            fs::write(root.join("in"), b"new").unwrap();
            fs::write(root.join("out"), b"old").unwrap();
            run(&root, &mut |_, _| DialogHit::Replace).unwrap();
            let log = fs::read_dir(root.join("log"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            let (rec, _file) = Receipt::read(&log).unwrap();
            assert!(rec.current().is_some());
            match scenario {
                0 => {
                    fs::write(&rec.destination, b"updated").unwrap();
                    assert!(rec.clean_confirmed().is_err());
                    assert_eq!(fs::read(&rec.backup).unwrap(), b"old");
                }
                1 => {
                    fs::rename(&rec.backup, root.join("away")).unwrap();
                    fs::write(&rec.backup, b"other").unwrap();
                    assert!(rec.clean_confirmed().is_err());
                    assert!(rec.restore().is_err());
                    assert_eq!(fs::read(&rec.backup).unwrap(), b"other");
                }
                _ => {
                    rec.clean_confirmed().unwrap();
                    assert!(!rec.backup.try_exists().unwrap());
                    assert_eq!(fs::read(&rec.destination).unwrap(), b"new");
                }
            }
        }
    }

    #[test]
    fn failed_receipt_keeps_original_and_removes_temporary_copy() {
        let root = sandbox();
        fs::write(root.join("in"), b"new").unwrap();
        fs::write(root.join("out"), b"old").unwrap();
        fs::write(root.join("log"), b"cannot create journal").unwrap();
        assert!(run(&root, &mut |_, _| DialogHit::Replace).is_err());
        assert_eq!(fs::read(root.join("out")).unwrap(), b"old");
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    }
}
