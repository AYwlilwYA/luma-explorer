use crate::state::{drive_root, format_bytes_adaptive as bytes};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PropertySummary {
    pub paths: Arc<Vec<PathBuf>>,
    pub title: String,
    pub detail: String,
    pub rows: Vec<(&'static str, String)>,
    pub progress: Option<f32>,
}

#[derive(Default)]
pub struct Volume {
    pub identity: Option<String>,
    pub label: String,
    pub fs: String,
    pub space: Option<(u64, u64)>,
}

#[cfg(windows)]
pub fn volume_identity(path: &Path) -> Option<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
    }};
    let dir = std::fs::OpenOptions::new().access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).ok()?;
    let mut name = [0u16; 512];
    let len = unsafe { GetFinalPathNameByHandleW(HANDLE(dir.as_raw_handle()), &mut name, VOLUME_NAME_GUID) } as usize;
    let full = String::from_utf16_lossy(name.get(..len)?);
    let guid = full.strip_prefix(r"\\?\Volume{")?.split_once('}')?.0;
    (guid.len() == 36).then(|| guid.to_ascii_lowercase())
}

pub enum Item {
    Drive(Volume),
    Folder(Option<u64>),
    CachedFolder(u64),
    File(u64),
    Unknown,
}

impl PropertySummary {
    pub fn loading(paths: Vec<PathBuf>) -> Self {
        let title = if paths.is_empty() {
            "此电脑属性".into()
        } else if paths.iter().all(|p| drive_root(p).is_some()) {
            if paths.len() == 1 {
                format!("{} 驱动器属性", paths[0].display())
            } else {
                format!("{} 个驱动器的属性", paths.len())
            }
        } else {
            format!("{} 个项目的属性", paths.len())
        };
        Self {
            title,
            detail: "正在读取属性…".into(),
            paths: Arc::new(paths),
            rows: Vec::new(),
            progress: None,
        }
    }

    pub fn resolve(mut self, mut read: impl FnMut(&Path) -> Item) -> Option<Self> {
        let (mut drives, mut files, mut dirs, mut unknown) = (0, 0, 0, 0);
        let (mut total, mut free, mut size) = (Some(0u64), Some(0u64), Some(0u64));
        let mut roots = Vec::new();
        let mut volumes = std::collections::HashSet::new();
        let mut repeated = false;
        let mut estimated = false;
        for path in self.paths.iter() {
            if Arc::strong_count(&self.paths) == 1 { return None; }
            match read(path) {
                Item::Drive(v) => {
                    drives += 1;
                    roots.push(path.to_string_lossy().to_string());
                    if v.identity.is_some_and(|id| !volumes.insert(id)) {
                        repeated = true;
                        continue;
                    }
                    total = total.and_then(|t| t.checked_add(v.space?.0));
                    free = free.and_then(|t| t.checked_add(v.space?.1));
                    if self.paths.len() == 1 {
                        self.detail = if v.label.is_empty() { "驱动器".into() } else { v.label };
                        self.rows.push(("文件系统", if v.fs.is_empty() { "不可用".into() } else { v.fs }));
                    }
                }
                Item::File(n) => {
                    files += 1;
                    size = size.and_then(|t| t.checked_add(n));
                }
                Item::CachedFolder(n) => {
                    estimated = true;
                    dirs += 1;
                    size = size.and_then(|t| t.checked_add(n));
                }
                Item::Folder(n) => {
                    dirs += 1;
                    size = size.and_then(|t| t.checked_add(n?));
                }
                Item::Unknown => unknown += 1,
            }
        }
        if self.paths.is_empty() {
            self.detail = "没有可显示的驱动器".into();
        } else if drives == self.paths.len() {
            if drives > 1 {
                self.detail = roots.iter().map(|r| &r[..2]).collect::<Vec<_>>().join("   ");
                if repeated { self.detail.push_str("  ·  相同卷只计算一次"); }
            }
            if let (Some(cap), Some(avail)) = (total, free)
                && avail <= cap && cap > 0
            {
                let used = cap - avail;
                self.progress = Some(used as f32 / cap as f32);
                self.rows.extend([("总容量", bytes(cap)), ("已使用", bytes(used)), ("可用空间", bytes(avail))]);
            } else {
                self.rows.push(("容量", if drives > 1 { "部分驱动器不可用，无法合计" } else { "不可用" }.into()));
            }
        } else {
            let mut counts = Vec::new();
            if drives > 0 { counts.push(format!("{drives} 个驱动器")); }
            if dirs > 0 { counts.push(format!("{dirs} 个文件夹")); }
            if files > 0 { counts.push(format!("{files} 个文件")); }
            if unknown > 0 { counts.push(format!("{unknown} 项不可用")); }
            self.detail = counts.join("，");
            let parent = self.paths[0].parent().filter(|p| self.paths.iter().all(|r| r.parent() == Some(p)));
            let location = parent.map(|p| p.display().to_string()).unwrap_or_else(|| "多个位置".into());
            self.rows.push(("位置", location));
            let size_display = if unknown > 0 || drives > 0 { "无法合计".into() }
                else if estimated && let Some(n) = size { format!("约 {}（含已缓存的文件夹大小）", bytes(n)) }
                else if let Some(n) = size { format!("{}（{n} 字节）", bytes(n)) }
                else { "部分文件夹大小未知，无法合计".into() };
            self.rows.push(("大小合计", size_display));
        }
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_properties_do_not_use_directory_metadata() {
        let state = PropertySummary::loading(vec![PathBuf::from("G:\\")]);
        let result = state.clone().resolve(|_| Item::Drive(Volume {
            label: "游戏".into(), fs: "NTFS".into(), space: Some((1000, 650)),
            ..Default::default()
        })).unwrap();
        assert!(result.title.contains("驱动器"));
        assert_eq!(result.rows[0], ("文件系统", "NTFS".to_string()));
        assert_eq!(result.rows[2].1, "350 B");
        assert_eq!(result.progress, Some(0.35));
    }

    #[test]
    fn two_letters_on_one_volume_count_capacity_once() {
        let state = PropertySummary::loading(vec!["C:\\".into(), "R:\\".into()]);
        let result = state.clone().resolve(|_| Item::Drive(Volume {
            identity: Some("same".into()), space: Some((400, 100)), ..Default::default()
        })).unwrap();
        assert_eq!(result.rows[0].1, "400 B");
        assert_eq!(result.rows[2].1, "100 B");
        assert!(result.detail.contains("相同卷只计算一次"));
    }

    #[test]
    fn multi_drive_space_requires_all_drives() {
        let state = PropertySummary::loading(vec!["C:\\".into(), "D:\\".into()]);
        let all = state.clone().resolve(|_| Item::Drive(Volume { space: Some((400, 120)), ..Default::default() })).unwrap();
        assert_eq!(all.rows[0].1, "800 B");
        assert_eq!(all.rows[1].1, "560 B");
        assert_eq!(all.rows[2].1, "240 B");
        let partial = state.clone().resolve(|p| Item::Drive(Volume {
            space: p.starts_with("C:\\").then_some((400, 120)), ..Default::default()
        })).unwrap();
        assert!(partial.progress.is_none());
        assert!(partial.rows[0].1.contains("无法合计"));
    }

    #[test]
    fn selected_folders_and_files_are_counted_once() {
        let state = PropertySummary::loading(vec!["a".into(), "b".into(), "foo.txt".into()]);
        let summary = state.clone().resolve(|p| if p.extension().is_some() { Item::File(20) } else { Item::Folder(Some(50)) }).unwrap();
        assert_eq!(summary.detail, "2 个文件夹，1 个文件");
        assert!(summary.rows[1].1.contains("120 字节"));
        let cached = state.clone().resolve(|_| Item::CachedFolder(100)).unwrap();
        assert!(cached.rows[1].1.starts_with("约 300 B"));
        let unknown = state.clone().resolve(|_| Item::Folder(None)).unwrap();
        assert!(unknown.rows[1].1.contains("无法合计"));
        drop((summary, cached, unknown));
        assert!(state.resolve(|_| unreachable!()).is_none());
    }
}
