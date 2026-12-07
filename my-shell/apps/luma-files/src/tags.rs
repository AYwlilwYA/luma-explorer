#![allow(dead_code)]
//! Persistent Finder-style colored file tags stored in `%LOCALAPPDATA%\LumaShell\luma-files-tags.json`.

use crate::state::{normalize_path_key, FileTag};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn tags_store_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("LumaShell");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("luma-files-tags.json")
}

pub fn load_tags() -> HashMap<String, FileTag> {
    let path = tags_store_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<HashMap<String, FileTag>>(&raw) else {
        return HashMap::new();
    };
    parsed
        .into_iter()
        .map(|(k, v)| (normalize_path_key(&k), v))
        .collect()
}

static TAG_WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn with_tags_lock<T>(target: &std::path::Path, f: impl FnOnce() -> T) -> Option<T> {
    let lock_path = target.with_extension("lock");
    let mut acquired = false;
    for attempt in 0..40u32 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(_) => {
                acquired = true;
                break;
            }
            Err(_) => {
                if let Ok(meta) = std::fs::metadata(&lock_path)
                    && let Ok(modified) = meta.modified()
                    && modified.elapsed().is_ok_and(|d| d.as_secs() >= 15)
                {
                    let _ = std::fs::remove_file(&lock_path);
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(5 + (attempt as u64).min(20)));
            }
        }
    }
    if !acquired {
        return None;
    }
    let out = f();
    let _ = std::fs::remove_file(&lock_path);
    Some(out)
}

fn write_tags_atomic(path: &std::path::Path, json: &str) -> bool {
    let seq = TAG_WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let tmp = path.with_file_name(format!("luma-files-tags.{pid}.{seq}.tmp"));
    if std::fs::write(&tmp, json).is_err() {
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

pub fn save_tags(tags: &HashMap<String, FileTag>) {
    let path = tags_store_path();
    let _ = with_tags_lock(&path, || {
        if let Ok(json) = serde_json::to_string_pretty(tags) {
            let _ = write_tags_atomic(&path, &json);
        }
    });
}

/// Atomically merges a single-window tag update onto the latest on-disk `luma-files-tags.json`
/// under a cross-process lock; never writes through a held lock.
pub fn merge_and_save_tags(updated_paths: &[String], tag: Option<FileTag>) -> HashMap<String, FileTag> {
    let path = tags_store_path();
    with_tags_lock(&path, || {
        let mut disk = load_tags();
        for p in updated_paths {
            let k = normalize_path_key(p);
            match tag {
                Some(t) => {
                    disk.insert(k, t);
                }
                None => {
                    disk.remove(&k);
                }
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&disk) {
            let _ = write_tags_atomic(&path, &json);
        }
        disk
    })
    .unwrap_or_else(load_tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_key_normalization_matches_drives_and_case() {
        assert_eq!(normalize_path_key("C:\\"), "c:");
        assert_eq!(normalize_path_key("c:"), "c:");
        assert_eq!(normalize_path_key("C:\\Users\\Admin\\"), "c:\\users\\admin");
        assert_eq!(normalize_path_key("c:\\users\\admin"), "c:\\users\\admin");
    }
}
