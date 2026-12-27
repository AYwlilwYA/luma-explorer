// ZIP 外部编辑使用独立副本。接收确认前后都核对文件身份。
use super::{DeleteIdentity, capture_delete_identity, is_reparse, zip_edit};
use rusqlite::{Connection, params};
use std::{
    fs::File,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Edit {
    archive: PathBuf,
    member: PathBuf,
    source: DeleteIdentity,
    baseline: DeleteIdentity,
    checksum: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Offer {
    id: String,
    edit: Edit,
    current: DeleteIdentity,
    checksum: u32,
}
impl Offer {
    pub(crate) fn same_copy_version(&self, other: &Self) -> bool {
        self.id == other.id
            && self.current == other.current
            && self.checksum == other.checksum
            && self.edit.member == other.edit.member
            && self.edit.archive == other.edit.archive
    }
    pub(crate) fn label(&self) -> String {
        let leaf = self
            .edit
            .archive
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        format!("{}  ›  {}", leaf, self.edit.member.display())
    }
    pub(crate) fn path(&self) -> Result<PathBuf> {
        path(&self.id, &self.edit)
    }
}
fn base() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("无法定位本地数据")?)
            .join("LumaShell"),
    )
}
pub(crate) fn root() -> Result<PathBuf> {
    Ok(base()?.join("ZIP Edits"))
}
fn path(id: &str, edit: &Edit) -> Result<PathBuf> {
    if id.len() != 32
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || !file_engine::archive::valid_member_path(&edit.member)
        || !edit.archive.is_absolute()
        || !edit
            .archive
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("zip"))
    {
        return Err("编辑记录无效".into());
    }
    Ok(root()?
        .join(id)
        .join(edit.member.file_name().ok_or("无效的文件名")?))
}
fn db_path() -> Result<PathBuf> {
    Ok(base()?.join("zip-edits.sqlite"))
}
fn db() -> Result<Connection> {
    let db = Connection::open(db_path()?).map_err(|_| "无法打开 ZIP 编辑记录")?;
    db.busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| "编辑记录正忙")?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS edits(id TEXT PRIMARY KEY,data TEXT NOT NULL,updated INTEGER NOT NULL);").map_err(|_|"无法初始化编辑记录")?;
    Ok(db)
}
fn regular(p: &Path) -> Result<DeleteIdentity> {
    let m = p.symlink_metadata().map_err(|_| "找不到编辑文件")?;
    if !m.is_file() || is_reparse(&m) {
        return Err("不支持链接文件".into());
    }
    capture_delete_identity(p).map_err(|e| e.0)
}
fn valid_dir(p: &Path) -> bool {
    p.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !is_reparse(&m))
}
fn locked(p: &Path) -> Result<File> {
    File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(p)
        .map_err(|_| "文件正在写入或不可读，关闭编辑器后重试".into())
}
fn persist(id: &str, edit: &Edit) -> Result<()> {
    let data = serde_json::to_string(edit).map_err(|_| "无法记录 ZIP 编辑状态")?;
    db()?
        .execute(
            "INSERT OR REPLACE INTO edits VALUES(?1,?2,unixepoch())",
            params![id, data],
        )
        .map_err(|_| "无法保存编辑记录")?;
    Ok(())
}
pub(crate) fn prepare(archive: &Path, member: &str) -> Result<PathBuf> {
    let source = regular(archive)?;
    let member = super::super::safe_archive_cache_member(
        &crate::state::normalize_archive_inner_path(member),
    )?;
    let id = format!(
        "{:032x}",
        unsafe { windows::Win32::System::Com::CoCreateGuid() }
            .map_err(|_| "无法创建编辑标识")?
            .to_u128()
    );
    let mut edit = Edit {
        archive: archive.to_owned(),
        member,
        baseline: source.clone(),
        checksum: 0,
        source,
    };
    let copy = path(&id, &edit)?;
    let dir = copy.parent().unwrap();
    let parent = root()?;
    std::fs::create_dir_all(&parent).map_err(|_| "无法创建 ZIP 副本目录")?;
    if !valid_dir(&parent) {
        return Err("副本目录不能是链接".into());
    }
    std::fs::create_dir(dir).map_err(|_| "无法创建独立编辑目录")?;
    let result = (|| {
        let _guard = locked(archive)?;
        if regular(archive)? != edit.source {
            return Err("压缩包已变化，请刷新".into());
        }
        match file_engine::archive::extract_zip_member(
            archive,
            &edit.member,
            &copy,
            512 * 1024 * 1024,
        ) {
            Ok(()) => {}
            Err(file_engine::Error::Unsupported) => {
                let (tmp, cache) = super::super::extract_archive_member_to_new_cache(
                    &archive.to_string_lossy(),
                    &edit.member.to_string_lossy(),
                    "open",
                )?;
                let _cache = super::super::PreviewCache(cache);
                regular(&tmp)?;
                std::fs::copy(tmp, &copy).map_err(|_| "无法创建编辑副本")?;
            }
            Err(_) => return Err("无法解压此 ZIP 成员，请检查加密状态、格式和大小".into()),
        }
        let guard = locked(&copy)?;
        edit.baseline = regular(&copy)?;
        edit.checksum = checksum(&guard)?;
        persist(&id, &edit)?;
        tracing::debug!(target:"luma_files::zip","edit_ready");
        Ok(copy.clone())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_dir(dir);
    }
    result
}
fn checksum(mut f: &File) -> Result<u32> {
    use std::io::Read;
    let mut buf = [0u8; 65536];
    let mut hash = crc32fast::Hasher::new();
    loop {
        let n = f.read(&mut buf).map_err(|_| "无法校验编辑副本")?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize())
}
pub(crate) fn pending(manual: bool) -> Result<Vec<Offer>> {
    if !db_path()?.exists() {
        return Ok(vec![]);
    }
    if !valid_dir(&root()?) {
        return Ok(vec![]);
    }
    let db = db()?;
    let mut query = db
        .prepare("SELECT id,data,updated<unixepoch()-86400 FROM edits ORDER BY updated DESC")
        .map_err(|_| "无法查询编辑记录")?;
    let mut rows = query.query([]).map_err(|_| "无法读取编辑记录")?;
    let mut out = vec![];
    let mut retire = vec![];
    while let Some(row) = rows.next().map_err(|_| "读取编辑记录失败")? {
        let id: String = row.get(0).map_err(|_| "记录损坏")?;
        let data: String = row.get(1).map_err(|_| "记录损坏")?;
        let Ok(edit) = serde_json::from_str::<Edit>(&data) else {
            continue;
        };
        let Ok(copy) = path(&id, &edit) else { continue };
        let dir = copy.parent().unwrap();
        if !valid_dir(dir) {
            continue;
        }
        let Ok(current) = regular(&copy) else {
            continue;
        };
        let expired = row.get::<_, bool>(2).unwrap_or(false);
        // 回到窗口时避免反复顺序读取大文件，手动及回收检查始终比对全文。
        if !manual && !expired && current == edit.baseline && current.size > 2 * 1024 * 1024 {
            continue;
        }
        let guard = match locked(&copy) {
            Ok(f) => f,
            Err(e) if manual && current != edit.baseline => return Err(e),
            Err(_) => continue,
        };
        let digest = checksum(&guard)?;
        drop(guard);
        if digest != edit.checksum || current.size != edit.baseline.size {
            out.push(Offer {
                id,
                edit,
                current,
                checksum: digest,
            });
        } else if expired {
            // 只回收未改动且未占用的自有副本，额外文件一律保留。
            if let Ok(f) = File::options()
                .read(true)
                .share_mode(0)
                .access_mode(
                    (windows::Win32::Storage::FileSystem::FILE_GENERIC_READ
                        | windows::Win32::Storage::FileSystem::DELETE)
                        .0,
                )
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
                .open(&copy)
            {
                use std::os::windows::io::AsRawHandle;
                use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};
                let handle = HANDLE(f.as_raw_handle());
                let mut info = BY_HANDLE_FILE_INFORMATION::default();
                if unsafe { GetFileInformationByHandle(handle, &mut info) }.is_ok()
                    && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
                    && info.nNumberOfLinks == 1
                    && same(&current, super::TargetStamp::from_info(info))
                    && checksum(&f).ok() == Some(edit.checksum)
                    && super::discard_stage(handle)
                {
                    drop(f);
                    let _ = std::fs::remove_dir(dir);
                    retire.push(id);
                }
            }
        }
    }
    drop(rows);
    for id in retire {
        let _ = db.execute("DELETE FROM edits WHERE id=?", [id]);
    }
    tracing::debug!(target:"luma_files::zip",count=out.len(),"edit_pending");
    Ok(out)
}
fn same(identity: &DeleteIdentity, key: super::TargetStamp) -> bool {
    identity.volume == Some(key.volume)
        && identity.index == Some((u64::from(key.id.0) << 32) | u64::from(key.id.1))
        && identity.modified == ((u64::from(key.written.0) << 32) | u64::from(key.written.1))
        && identity.size == ((u64::from(key.size.0) << 32) | u64::from(key.size.1))
}

// 只把本次已验证的替换回执传给未被改写的成员。
// 成员名匹配与 archive::rewrite_zip 一致，不能把同名旧副本升级成可覆盖的新版本。
fn member_key(member: &Path) -> String {
    member
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}
fn record_replacement(id: &str, before: &Edit, applied: &Edit) -> Result<usize> {
    let err = "已写回，但未能同步编辑记录，请保留编辑副本";
    let mut db = db().map_err(|_| err)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| err)?;
    let replaced = member_key(&before.member);
    let mut others = Vec::new();
    let mut found = false;
    {
        let mut stmt = tx.prepare("SELECT id,data FROM edits").map_err(|_| err)?;
        let mut rows = stmt.query([]).map_err(|_| err)?;
        while let Some(row) = rows.next().map_err(|_| err)? {
            let key: String = row.get(0).map_err(|_| err)?;
            let data: String = row.get(1).map_err(|_| err)?;
            let Ok(mut peer) = serde_json::from_str::<Edit>(&data) else {
                continue;
            };
            if key == id {
                if peer != *before {
                    return Err(err.into());
                }
                found = true;
            } else if peer.source == before.source
                && peer.archive.as_os_str() == before.archive.as_os_str()
                && member_key(&peer.member) != replaced
                && path(&key, &peer).is_ok()
            {
                peer.source = applied.source.clone();
                others.push((key, serde_json::to_string(&peer).map_err(|_| err)?));
            }
        }
    }
    if !found {
        return Err(err.into());
    }
    tx.execute(
        "UPDATE edits SET data=?1,updated=unixepoch() WHERE id=?2",
        params![serde_json::to_string(applied).map_err(|_| err)?, id],
    )
    .map_err(|_| err)?;
    // 未写回的副本保留原编辑时间和内容基线。
    for (key, data) in &others {
        tx.execute("UPDATE edits SET data=?1 WHERE id=?2", params![data, key])
            .map_err(|_| err)?;
    }
    tx.commit().map_err(|_| err)?;
    Ok(others.len())
}
pub(crate) fn commit(offer: Offer) -> Result<()> {
    let copy = offer.path()?;
    if !valid_dir(&root()?) || !valid_dir(copy.parent().unwrap()) {
        return Err("编辑目录已变化".into());
    }
    let _guard = locked(&copy)?;
    if regular(&copy)? != offer.current || checksum(&_guard)? != offer.checksum {
        return Err("确认期间又有保存，请重新检查".into());
    }
    let mut edit = offer.edit.clone();
    if regular(&edit.archive)? != edit.source {
        return Err("原压缩包已被修改或替换，未覆盖".into());
    }
    let prefix = edit.member.parent().ok_or("无效成员")?;
    let (_, receipt) =
        zip_edit::update_with_receipt(&edit.archive, &edit.source, prefix, &[copy], &[])?;
    edit.source = regular(&edit.archive).map_err(|_| "已写回，未能核对新压缩包")?;
    if !receipt.is_some_and(|key| same(&edit.source, key)) {
        return Err("已写回，但新压缩包发生变化，请重新打开".into());
    }
    edit.baseline = offer.current;
    edit.checksum = offer.checksum;
    let peers = record_replacement(&offer.id, &offer.edit, &edit)?;
    tracing::debug!(target:"luma_files::zip",peers,"edit_committed");
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "固定客机"]
fn zip_external_roundtrip() {
    let dir = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("external");
    std::fs::create_dir_all(&dir).unwrap();
    let zip = dir.join("外部.zip");
    let item = dir.join("目标.txt");
    std::fs::write(&zip, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
    std::fs::write(&item, b"initial").unwrap();
    zip_edit::update(
        &zip,
        &regular(&zip).unwrap(),
        Path::new("sub"),
        &[item],
        &[],
    )
    .unwrap();
    let member = "sub/目标.txt";
    let copy = prepare(&zip, member).unwrap();
    let check = || {
        pending(false)
            .unwrap()
            .into_iter()
            .find(|o| o.path().unwrap() == copy)
    };
    assert!(check().is_none());
    std::fs::write(&copy, b"update1").unwrap();
    let first = check().unwrap();
    std::fs::write(&copy, b"update2").unwrap();
    assert!(commit(first).is_err());
    for data in ["update2new", "third"] {
        std::fs::write(&copy, data).unwrap();
        commit(check().unwrap()).unwrap();
        assert!(check().is_none());
        let verify = dir.join(data);
        file_engine::archive::extract_zip_member(&zip, Path::new(member), &verify, 100).unwrap();
        assert_eq!(std::fs::read_to_string(verify).unwrap(), data);
    }
    std::fs::write(&copy, b"unsaved").unwrap();
    let last = check().unwrap();
    std::fs::rename(&zip, dir.join("saved.zip")).unwrap();
    std::fs::write(&zip, b"replacement").unwrap();
    assert!(commit(last).is_err());
    assert_eq!(std::fs::read(&zip).unwrap(), b"replacement");
    assert_eq!(std::fs::read(copy).unwrap(), b"unsaved");
}

#[cfg(test)]
#[test]
#[ignore = "固定客机"]
fn zip_external_siblings() {
    let dir = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("siblings");
    std::fs::create_dir_all(&dir).unwrap();
    let zip = dir.join("多个成员.zip");
    let source = dir.join("笔记.txt");
    std::fs::write(&zip, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
    for parent in ["甲", "乙", "丙"] {
        std::fs::write(&source, parent).unwrap();
        zip_edit::update(
            &zip,
            &regular(&zip).unwrap(),
            Path::new(parent),
            std::slice::from_ref(&source),
            &[],
        )
        .unwrap();
    }
    let a = prepare(&zip, "甲/笔记.txt").unwrap();
    let duplicate = prepare(&zip, "甲/笔记.txt").unwrap();
    let b = prepare(&zip, "乙/笔记.txt").unwrap();
    let c = prepare(&zip, "丙/笔记.txt").unwrap();
    let find = |p: &Path| {
        pending(true)
            .unwrap()
            .into_iter()
            .find(|o| o.path().unwrap() == p)
    };
    for (p, text) in [(&a, "first"), (&duplicate, "conflicting"), (&b, "second")] {
        std::fs::write(p, text).unwrap();
    }
    let old = find(&b).unwrap();
    commit(find(&a).unwrap()).unwrap();
    let new = find(&b).unwrap();
    assert!(new.same_copy_version(&old));
    assert_ne!(new.edit.source, old.edit.source);
    assert!(commit(old).is_err());
    assert!(commit(find(&duplicate).unwrap()).is_err());
    commit(new).unwrap();
    std::fs::write(&c, "third").unwrap();
    commit(find(&c).unwrap()).unwrap();
    std::fs::write(&a, "first-again").unwrap();
    commit(find(&a).unwrap()).unwrap();
    assert!(commit(find(&duplicate).unwrap()).is_err());
    assert_eq!(std::fs::read_to_string(duplicate).unwrap(), "conflicting");
    for (parent, text) in [("甲", "first-again"), ("乙", "second"), ("丙", "third")] {
        let verify = dir.join(parent);
        file_engine::archive::extract_zip_member(
            &zip,
            &Path::new(parent).join("笔记.txt"),
            &verify,
            100,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(verify).unwrap(), text);
    }
    assert!(find(&a).is_none() && find(&b).is_none() && find(&c).is_none());
    assert_eq!(
        member_key(Path::new("a/B.txt")),
        member_key(Path::new("A\\b.txt"))
    );
}
