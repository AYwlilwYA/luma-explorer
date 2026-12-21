use std::{
    fs,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_STANDARD_INFO,
        FileStandardInfo, GetFileInformationByHandleEx,
    },
};

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub bytes: u128,
    allocated: u128,
    files: u64,
    dirs: u64,
    skipped: u64,
    missing_alloc: bool,
}

fn allocation(path: &Path) -> Option<u64> {
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let mut info = FILE_STANDARD_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
        .ok()?;
    }
    info.AllocationSize.try_into().ok()
}

impl Stats {
    pub fn total(&self) -> Option<u64> {
        (self.skipped == 0)
            .then(|| u64::try_from(self.bytes).ok())
            .flatten()
    }

    pub fn labels(&self, done: bool) -> (String, String, String) {
        let format = |n: u128| {
            format!(
                "{}（{n} 字节）",
                crate::state::format_bytes_adaptive(n.min(u64::MAX as u128) as u64)
            )
        };
        let prefix = if !done {
            "统计中 · "
        } else if self.skipped > 0 {
            "部分 · "
        } else {
            ""
        };
        let mut counts = format!("{} 个文件夹，{} 个文件", self.dirs, self.files);
        if self.skipped > 0 {
            counts.push_str(&format!("，跳过 {} 项", self.skipped));
        }
        (
            format!("{prefix}{}", format(self.bytes)),
            if self.missing_alloc {
                "无法完整读取".into()
            } else {
                format!("{prefix}{}", format(self.allocated))
            },
            counts,
        )
    }
}

pub fn scan(
    root: &Path,
    disk: bool,
    stop: impl Fn() -> bool,
    mut update: impl FnMut(&Stats),
) -> Option<Stats> {
    let mut stats = Stats::default();
    let mut stack = vec![root.to_owned()];
    let mut last = std::time::Instant::now();
    while let Some(dir) = stack.pop() {
        if stop() {
            return None;
        }
        if !fs::symlink_metadata(&dir)
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
        {
            stats.skipped += 1;
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            stats.skipped += 1;
            continue;
        };
        for entry in entries {
            if stop() {
                return None;
            }
            if last.elapsed().as_millis() >= 200 {
                update(&stats);
                last = std::time::Instant::now();
            }
            let Ok(entry) = entry else {
                stats.skipped += 1;
                continue;
            };
            let Ok(md) = entry.metadata() else {
                stats.skipped += 1;
                continue;
            };
            if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                stats.skipped += 1;
            } else if md.is_dir() {
                stats.dirs += 1;
                stack.push(entry.path());
            } else {
                stats.files += 1;
                stats.bytes += md.len() as u128;
                if disk && !stats.missing_alloc {
                    if let Some(n) = allocation(&entry.path()) {
                        stats.allocated += n as u128;
                    } else {
                        stats.missing_alloc = true;
                    }
                }
            }
        }
    }
    Some(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_counts_and_cancel() {
        let dir = std::env::temp_dir().join(format!(
            "props-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("a/b")).unwrap();
        assert_eq!(scan(&dir, true, || false, |_| {}).unwrap().total(), Some(0));
        fs::write(dir.join("one"), b"123").unwrap();
        fs::write(dir.join("a/b/two"), [0u8; 9000]).unwrap();
        let s = scan(&dir, true, || false, |_| {}).unwrap();
        assert_eq!((s.total(), s.files, s.dirs), (Some(9003), 2, 2));
        assert!(!s.missing_alloc && s.allocated >= 9000);
        assert!(s.labels(true).0.contains("9003 字节"));
        assert!(scan(&dir, false, || true, |_| {}).is_none());
        let missing = scan(&dir.join("missing"), false, || false, |_| {}).unwrap();
        assert_eq!(missing.total(), None);
        assert!(missing.labels(true).0.contains("部分"));
    }
}
