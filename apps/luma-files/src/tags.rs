#![allow(dead_code)]
//! Persistent Finder-style colored file tags stored in `%LOCALAPPDATA%\LumaShell\luma-files-tags.json`.

use crate::state::{normalize_path_key, FileTag};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn tags_store_path() -> PathBuf {
    let dir = crate::config::store_dir();
    dir.join("luma-files-tags.json")
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    pub names: BTreeMap<u64, String>,
}

impl Catalog {
    pub fn label(&self, tag: FileTag) -> &str {
        match tag {
            FileTag::Custom(id) => self.names.get(&id).map(String::as_str).unwrap_or("未知标记"),
            _ => tag.label(),
        }
    }

    pub fn has(&self, tag: FileTag) -> bool {
        !matches!(tag, FileTag::Custom(id) if !self.names.contains_key(&id))
    }

    pub fn all(&self) -> impl Iterator<Item = FileTag> + '_ {
        self.names.keys().rev().copied().map(FileTag::Custom).chain(FileTag::ALL)
    }

    pub fn validated_name(&self, text: &str, existing: Option<FileTag>) -> Result<String, String> {
        let name = text.trim();
        if name.is_empty() || name.chars().count() > 24 || text.chars().any(char::is_control) {
            return Err("名称限 1 至 24 个字符，不能包含换行或控制符".into());
        }
        if name == "未标记" || self.all().any(|tag|
            Some(tag) != existing && self.label(tag).to_lowercase() == name.to_lowercase()) {
            return Err("该标记名称已在使用，请换一个名称".into());
        }
        Ok(name.into())
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Store {
    version: u8,
    next_id: u64,
    names: BTreeMap<u64, String>,
    pub bindings: HashMap<String, FileTag>,
}

impl Default for Store {
    fn default() -> Self {
        Self { version: 2, next_id: 1, names: Default::default(), bindings: Default::default() }
    }
}

pub enum Change {
    Create(String, Vec<String>),
    Rename(FileTag, String, String),
    Delete(FileTag, String, usize),
    Assign(Vec<String>, Option<FileTag>),
}

pub enum Edit {
    Create(Vec<String>),
    Rename(FileTag, String),
    Delete(FileTag, String, usize),
}

impl Edit {
    pub fn request(&self, input: &str, catalog: &Catalog) -> Result<Change, String> {
        Ok(match self {
            Self::Create(paths) => Change::Create(catalog.validated_name(input, None)?, paths.clone()),
            Self::Rename(tag, old) => Change::Rename(*tag, old.clone(), catalog.validated_name(input, Some(*tag))?),
            Self::Delete(tag, old, count) => Change::Delete(*tag, old.clone(), *count),
        })
    }
}

impl Store {
    pub fn unpack(self) -> (Catalog, HashMap<String, FileTag>) {
        (Catalog { names: self.names }, self.bindings)
    }

    fn update(&mut self, change: Change) -> Result<String, String> {
        let catalog = Catalog { names: self.names.clone() };
        let stale = "标记已被其他窗口修改，请刷新后再试";
        let assign = |map: &mut HashMap<String, FileTag>, paths: Vec<String>, tag: Option<FileTag>| {
            for path in paths {
                let key = normalize_path_key(&path);
                if let Some(tag) = tag { map.insert(key, tag); } else { map.remove(&key); }
            }
        };
        match change {
            Change::Create(text, paths) => {
                let name = catalog.validated_name(&text, None)?;
                let id = self.next_id;
                self.next_id = id.checked_add(1).ok_or("标记数量已达上限")?;
                self.names.insert(id, name);
                let count = paths.len();
                assign(&mut self.bindings, paths, Some(FileTag::Custom(id)));
                Ok(if count == 0 { "已创建标记".into() } else { format!("已创建标记并应用到 {count} 个项目") })
            }
            Change::Rename(tag @ FileTag::Custom(id), old, text) if self.names.get(&id) == Some(&old) => {
                self.names.insert(id, catalog.validated_name(&text, Some(tag))?);
                Ok("已重命名标记".into())
            }
            Change::Delete(tag @ FileTag::Custom(id), old, count) if self.names.get(&id) == Some(&old) => {
                if self.bindings.values().filter(|&&v| v == tag).count() != count { return Err(stale.into()); }
                self.names.remove(&id);
                self.bindings.retain(|_, v| *v != tag);
                Ok("已删除标记，文件保持原样".into())
            }
            Change::Assign(paths, tag) if tag.is_none_or(|t| catalog.has(t)) => {
                if paths.is_empty() { return Err("请先选择文件或文件夹".into()); }
                let count = paths.len();
                assign(&mut self.bindings, paths, tag);
                Ok(match tag {
                    Some(t) => format!("已为 {count} 个项目添加「{}」", catalog.label(t)),
                    None => format!("已移除 {count} 个项目的标记"),
                })
            }
            _ => Err(stale.into()),
        }
    }
}

fn read_from(path: &Path) -> Result<Store, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        Err(_) => return Err("无法读取本地标记，原数据未改动".into()),
    };
    let invalid = "标记数据损坏或版本不受支持，原数据未改动";
    let mut data = serde_json::from_slice::<Store>(&bytes)
        .or_else(|_| serde_json::from_slice::<HashMap<String, FileTag>>(&bytes)
            .map(|bindings| Store { bindings, ..Default::default() }))
        .map_err(|_| invalid.to_owned())?;
    if data.version != 2 || data.next_id == 0 || data.names.keys().any(|&id| id == 0 || id >= data.next_id)
        || data.bindings.values().any(|tag| matches!(tag, FileTag::Custom(id) if !data.names.contains_key(id))) {
        return Err(invalid.into());
    }
    let mut normalized = HashMap::with_capacity(data.bindings.len());
    for (path, tag) in data.bindings {
        if normalized.insert(normalize_path_key(&path), tag).is_some_and(|old| old != tag) {
            return Err(invalid.into());
        }
    }
    data.bindings = normalized;
    Ok(data)
}

pub type Reply = Result<(Store, String), String>;

fn update_at(path: &Path, change: Change) -> Reply {
    with_tags_lock(path, || {
        let mut store = read_from(path)?;
        let message = store.update(change)?;
        let json = serde_json::to_string_pretty(&store).map_err(|_| "标记编码失败".to_owned())?;
        if !write_tags_atomic(path, &json) { return Err("未能保存标记，请检查本地存储".into()); }
        Ok((store, message))
    }).unwrap_or_else(|| Err("其他窗口正在更新标记，请稍后重试".into()))
}

pub fn submit(change: Option<Change>) -> Result<std::sync::mpsc::Receiver<Reply>, String> {
    let path = tags_store_path();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("files-tags".into()).spawn(move || {
        let result = match change {
            Some(action) => update_at(&path, action),
            None => read_from(&path).map(|data| (data, String::new())),
        };
        let _ = tx.send(result);
    }).map_err(|_| "无法启动标记后台任务".to_owned())?;
    Ok(rx)
}

static TAG_WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn with_tags_lock<T>(target: &std::path::Path, f: impl FnOnce() -> T) -> Option<T> {
    let lock_path = target.with_extension("lock");
    let mut held = None;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    for attempt in 0..40u32 {
        match options.open(&lock_path) {
            Ok(lock) => {
                held = Some(lock);
                break;
            }
            Err(_) => {
                if let Ok(meta) = std::fs::metadata(&lock_path)
                    && let Ok(modified) = meta.modified()
                    && modified.elapsed().is_ok_and(|d| d.as_secs() >= 15)
                    && std::fs::remove_file(&lock_path).is_ok()
                {
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(5 + (attempt as u64).min(20)));
            }
        }
    }
    let lock = held?;
    let out = f();
    drop(lock);
    let _ = std::fs::remove_file(&lock_path);
    Some(out)
}

fn write_tags_atomic(path: &std::path::Path, json: &str) -> bool {
    let seq = TAG_WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let tmp = path.with_file_name(format!("luma-files-tags.{pid}.{seq}.tmp"));
    use std::io::Write;
    let Ok(mut temp) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) else {
        return false;
    };
    let written = temp.write_all(json.as_bytes()).and_then(|()| temp.sync_all());
    drop(temp);
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w = HSTRING::from(tmp.to_string_lossy().as_ref());
        let dst_w = HSTRING::from(path.to_string_lossy().as_ref());
        let ok = unsafe {
            MoveFileExW(&src_w, &dst_w, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH).is_ok()
        };
        if !ok {
            let _ = std::fs::remove_file(&tmp);
        }
        return ok;
    }
    #[cfg(not(windows))]
    {
        let ok = std::fs::rename(&tmp, path).is_ok();
        if !ok {
            let _ = std::fs::remove_file(&tmp);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_tags_do_not_report_success() {
        let path = tags_store_path();
        std::fs::write(&path, "{").unwrap();
        assert!(update_at(&path, Change::Assign(vec!["sample".to_owned()], Some(FileTag::Red))).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
    }

    #[test]
    fn file_tags_create_assign_rename_remove_delete_and_legacy_roundtrip() {
        let root = crate::config::store_dir();
        let path = root.join("markers.json");
        let file = root.join("real.txt");
        let key = file.to_string_lossy().to_string();
        std::fs::write(&file, b"untouched").unwrap();
        std::fs::write(&path, r#"{"C:\\Old.txt":"Red"}"#).unwrap();
        let (saved, _) = update_at(&path, Change::Create(" 整理 ".into(), vec![key.clone()])).unwrap();
        let tag = FileTag::Custom(1);
        assert_eq!(saved.bindings[&normalize_path_key(&key)], tag);
        assert_eq!(saved.bindings[r"c:\old.txt"], FileTag::Red);
        assert!(update_at(&path, Change::Create("整理".into(), vec![])).is_err());
        update_at(&path, Change::Rename(tag, "整理".into(), "复核".into())).unwrap();
        let data = read_from(&path).unwrap();
        assert_eq!(data.names[&1], "复核");
        assert_eq!(data.bindings[&normalize_path_key(&key)], tag);
        update_at(&path, Change::Assign(vec![key.clone()], None)).unwrap();
        assert_eq!(read_from(&path).unwrap().bindings.len(), 1);
        update_at(&path, Change::Assign(vec![key.clone(), "second".into()], Some(tag))).unwrap();
        assert!(update_at(&path, Change::Delete(tag, "复核".into(), 1)).is_err());
        update_at(&path, Change::Delete(tag, "复核".into(), 2)).unwrap();
        assert!(update_at(&path, Change::Assign(vec![key], Some(tag))).is_err());
        assert_eq!(read_from(&path).unwrap().bindings.len(), 1);
        assert_eq!(std::fs::read(&file).unwrap(), b"untouched");
    }

    #[test]
    fn concurrent_file_tags_preserve_distinct_bindings() {
        let path = crate::config::store_dir().join("shared.json");
        let writers: Vec<_> = (0..5).map(|n| {
            let path = path.clone();
            std::thread::spawn(move || {
                update_at(&path, Change::Create(format!("标签{n}"), vec![format!("dir/{n}")])).unwrap();
            })
        }).collect();
        for writer in writers { writer.join().unwrap(); }
        let (catalog, tags) = read_from(&path).unwrap().unpack();
        assert_eq!(catalog.names.len(), 5);
        assert_eq!(tags.len(), 5);
        for n in 0..5 {
            assert_eq!(catalog.label(tags[&normalize_path_key(&format!("dir/{n}"))]), format!("标签{n}"));
        }
    }

    #[test]
    fn file_tags_reject_duplicate_and_stale_operations() {
        let mut store = Store::default();
        for name in ["", "  ", "未标记", "核心源码", "a\nb"] {
            assert!(store.update(Change::Create(name.into(), vec![])).is_err());
        }
        store.update(Change::Create("Review".into(), vec![])).unwrap();
        assert!(store.update(Change::Create("review".into(), vec![])).is_err());
        assert!(store.update(Change::Rename(FileTag::Custom(1), "old".into(), "new".into())).is_err());
        assert!(store.update(Change::Delete(FileTag::Red, "核心源码".into(), 0)).is_err());
    }

    #[test]
    fn path_key_normalization_matches_drives_and_case() {
        assert_eq!(normalize_path_key("C:\\"), "c:");
        assert_eq!(normalize_path_key("c:"), "c:");
        assert_eq!(normalize_path_key("C:\\Users\\Admin\\"), "c:\\users\\admin");
        assert_eq!(normalize_path_key("c:\\users\\admin"), "c:\\users\\admin");
    }
}
